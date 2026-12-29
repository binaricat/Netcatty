use super::feedback::{Batch, Confirmation, Status, batch};
use super::*;
use crate::runtime::vault_runtime::chat_sessions::protected_title_version;

pub(crate) fn regenerate(
    owner: gpui_kit::WindowId,
    state: &AiChatPanelState,
    ids: Vec<String>,
    cx: &mut App,
) {
    start(owner, state, ids, None, cx);
}

pub(crate) fn confirmed(
    owner: gpui_kit::WindowId,
    state: &AiChatPanelState,
    request: Confirmation,
    cx: &mut App,
) {
    start(owner, state, request.ids, Some(request.approvals), cx);
}

fn start(
    owner: gpui_kit::WindowId,
    state: &AiChatPanelState,
    mut ids: Vec<String>,
    approvals: Option<HashMap<String, (String, i64)>>,
    cx: &mut App,
) {
    let mut seen = BTreeSet::new();
    ids.retain(|id| seen.insert(id.clone()));
    if ids.is_empty() {
        return;
    }
    let (p, svc) = ensure_ai_runtime(owner, state, cx);
    let mut panel = p.lock();
    let shared = batch(state, &panel, cx);
    if shared.lock().busy() {
        return;
    }
    let Some(store) = panel.history_store.clone() else {
        return;
    };
    let records = match if let [id] = ids.as_slice() {
        store.read_one(id).map(|row| row.into_iter().collect())
    } else {
        store.read()
    } {
        Ok(rows) => rows,
        Err(e) => {
            crate::chrome::overlays::toast_error(e.to_string(), None);
            return;
        }
    };
    let by_id: HashMap<_, _> = records
        .iter()
        .filter_map(|r| Some((r["id"].as_str()?, r)))
        .collect();
    let protected: HashMap<_, _> = ids
        .iter()
        .filter_map(|id| {
            let row = by_id.get(id.as_str())?;
            Some((
                id.clone(),
                (
                    row["title"].as_str()?.to_owned(),
                    protected_title_version(row)?,
                ),
            ))
        })
        .collect();
    if approvals.is_none() && !protected.is_empty() {
        panel.manager.title_confirmation = Some(Confirmation {
            bulk: panel.manager.selection || ids.len() > 1,
            ids,
            approvals: protected,
        });
        drop(panel);
        cx.refresh_windows();
        return;
    }
    let approvals = approvals.unwrap_or_default();
    let labels = netcatty_ui::i18n::Messages::current(cx);
    panel.refresh_providers_from_settings();
    let privacy_ok = sync_privacy_to_service(&panel, &svc).is_ok();
    let config = configured_template(&panel, labels, true);
    drop(panel);

    let runtime = crate::tokio_bridge::TokioRuntime::handle(cx);
    let trace = Arc::new(diagnostics::Trace::new(
        state.settings_dir.clone().filter(|_| state.plugin.is_none()),
        ids.len(),
        runtime.clone(),
    ));
    let mut work = Vec::new();
    let mut rows = HashMap::new();
    for (index, id) in ids.iter().enumerate() {
        let status = if let Some(row) = by_id.get(id.as_str()) {
            if protected.get(id) != approvals.get(id) {
                Status::Skipped(if approvals.contains_key(id) {
                    "changed"
                } else {
                    "protected"
                })
            } else if !privacy_ok {
                Status::Failed("requestFailed")
            } else if config.is_none() {
                Status::Skipped("noModel")
            } else {
                let text = prompt(row);
                if text.is_empty() {
                    Status::Skipped("empty")
                } else if let Some(job) = store.opening_title_request(id, &CancellationToken::new())
                {
                    // Keep the request registered while queued as well. Renaming or
                    // deleting a chat must cancel it before its excerpts are sent.
                    work.push((
                        index + 1,
                        id.clone(),
                        row["title"].as_str().unwrap_or_default().to_owned(),
                        approvals.get(id).map(|(_, stamp)| *stamp),
                        text,
                        job,
                    ));
                    Status::Queued
                } else {
                    Status::Skipped("busy")
                }
            }
        } else {
            Status::Skipped("missing")
        };
        if !status.pending() {
            trace.immediate(index + 1, status);
        }
        rows.insert(id.clone(), status);
    }
    *shared.lock() = Batch { order: ids, rows };
    cx.refresh_windows();
    let Some((req, style, context)) = config else { return };
    if work.is_empty() {
        return;
    }
    let mut remaining = work.len();
    let (tx, rx) = async_channel::bounded(2);
    runtime.spawn(async move {
        stream::iter(work).for_each_concurrent(2, |(index, id, expected, approval, text, job)| {
            let trace = trace.clone();
            let tx = tx.clone();
            let req = req.clone();
            let svc = svc.clone();
            let style = style.clone();
            let store = store.clone();
            async move {
                let mut observation = trace.item(index);
                if job.cancel.is_cancelled() {
                    trace.complete(observation, Status::Skipped("cancelled"));
                    let _ = tx.send((id, Status::Skipped("cancelled"))).await;
                    return;
                }
                if tx.send((id.clone(), Status::Running)).await.is_err() {
                    trace.complete(observation, Status::Skipped("cancelled"));
                    return;
                }
                observation.preparing();
                let call = async {
                    let content = if let Some(style) = style {
                        format!("Custom naming template: {}\n\nConversation excerpts:\n{text}",serde_json::json!(style))
                    } else { text };
                    let title = generate_observed(&svc, req, content, &job.cancel, Some((&mut observation, context)))
                        .await.inspect_err(|e| observation.failed(e))?;
                    observation.applying();
                    store.apply_generated_title(&id, &expected, approval, &title)
                        .map_err(|e| e.to_string())
                };
                let status = tokio::select! {
                    biased;
                    _ = job.cancel.cancelled() => Status::Skipped("cancelled"),
                    result = tokio::time::timeout(std::time::Duration::from_secs(30), call) => match result {
                        Ok(result) => Status::outcome(result),
                        Err(_) => {
                            job.cancel.cancel();
                            Status::Failed("timedOut")
                        }
                    }
                };
                trace.complete(observation, status);
                drop(job);
                let _ = tx.send((id, status)).await;
            }
        }).await;
    });
    let dir = state.settings_dir.clone();
    cx.spawn(async move |cx: &mut AsyncApp| {
        while let Ok((id, status)) = rx.recv().await {
            if !status.pending() {
                remaining -= 1;
            }
            shared.lock().rows.insert(id, status);
            cx.update(|cx| {
                if status == Status::Updated {
                    if let Some(dir) = &dir {
                        history_files::reload(dir, cx);
                    }
                }
                cx.refresh_windows();
            });
        }
        // A new batch may already have started after the last outcome.
        if remaining == 0 {
            return;
        }
        for status in shared.lock().rows.values_mut() {
            if status.pending() {
                *status = Status::Failed("requestFailed");
            }
        }
        cx.update(|cx| cx.refresh_windows());
    })
    .detach();
}
