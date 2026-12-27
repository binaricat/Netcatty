//! First-turn title generation uses only the first two user messages.
use super::*;
use serde_json::Value;

fn excerpt(text: &str) -> String {
    let normalized = text
        .chars()
        .map(|c| if c.is_ascii_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let prefix = history_search::prefix(&normalized, 600);
    if prefix.len() == normalized.len() {
        return normalized;
    }
    let mut cut = prefix;
    if let Some(i) = prefix.rfind('[') {
        let tail = &prefix[i..];
        if (tail.starts_with("[NC_") || "[NC_".starts_with(tail))
            && !tail.contains(']')
            && normalized[i..].contains(']')
        {
            cut = prefix[..i].trim_end();
        }
    }
    format!("{cut}...")
}

fn prompt(record: &Value) -> String {
    let mut parts = Vec::new();
    let mut units = 0;
    for message in record["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["role"] == "user" && m["cattyInputRejected"] != true)
        .take(2)
    {
        let raw = message["content"].as_str().unwrap_or_default();
        let mut text = excerpt(&manager_titles::redact(raw));
        if text.is_empty() {
            let names = message["attachments"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|a| a["filename"].as_str().or_else(|| a["name"].as_str()))
                .filter(|name| !name.is_empty())
                .map(manager_titles::redact)
                .collect::<Vec<_>>()
                .join(", ");
            text = excerpt(&names);
        }
        if text.is_empty() {
            continue;
        }
        units += text.encode_utf16().count();
        if units > 1200 {
            break;
        }
        parts.push(text);
    }
    parts.join("\n")
}

pub(super) fn start(
    runtime: &Arc<Mutex<LiveAiPanelRuntime>>,
    svc: Arc<CattyAiService>,
    id: String,
    expected: String,
    turn: CancellationToken,
    cx: &mut App,
) {
    if turn.is_cancelled() {
        return;
    }
    let labels = netcatty_ui::i18n::Messages::current(cx);
    let panel = runtime.lock();
    let Some(dir) = panel.settings_dir.clone() else {
        return;
    };
    let Ok(settings) = SettingsRuntime::open_in_dir(dir.clone()) else {
        return;
    };
    if settings
        .settings()
        .ai
        .extras
        .get("autoLlmTitle")
        .and_then(Value::as_bool)
        == Some(false)
        || manager_titles::sync_privacy_to_service(&panel, &svc).is_err()
    {
        return;
    }
    let Some(store) = panel.history_store.clone() else {
        return;
    };
    let Some(job) = store.opening_title_request(&id, &turn) else {
        return;
    };
    let Some((mut request, _)) = manager_titles::template(&panel, labels) else {
        return;
    };
    drop(panel);
    let language = match labels.locale() {
        "zh" | "zh-CN" => "Simplified Chinese",
        "zh-TW" => "Traditional Chinese",
        "ar" => "Arabic",
        "es" => "Spanish",
        "ru" => "Russian",
        "ja" => "Japanese",
        "ko" => "Korean",
        "fr" => "French",
        "de" => "German",
        _ => "English",
    };
    request.system_prompt = Some(format!(
        "You write a concise title for a chat session. Reply with ONLY the title: at most 50 characters, one line, no quotes, no markdown, no explanation. Prefer the user's concrete goal or topic over a generic opening. Write the title in {language}."
    ));
    let task=crate::tokio_bridge::TokioRuntime::handle(cx).spawn(async move{
        let records=store.read().ok()?;
        let record=records.iter().find(|row|row["id"]==id && row["title"]==expected && crate::runtime::vault_runtime::chat_sessions::protected_title_version(row).is_none())?;
        let text=prompt(record);
        if text.is_empty() || job.cancel.is_cancelled(){return None;}
        let result=tokio::select!{
            _=job.cancel.cancelled()=>return None,
            result=tokio::time::timeout(std::time::Duration::from_secs(30),manager_titles::generate(&svc,request,text,&job.cancel))=>result,
        };
        let title=match result {
            Ok(Ok(title))=>title,
            _=>{job.cancel.cancel();return None;}
        };
        if job.cancel.is_cancelled(){return None;}
        store.promote_opening_title(&id,&expected,&title).ok().filter(|did|*did)
    });
    cx.spawn(async move |cx| {
        if matches!(task.await, Ok(Some(true))) {
            let _ = cx.update(|cx| history_files::reload(&dir, cx));
        }
    })
    .detach();
}
