use super::*;
use crate::ai::{permission_grants, secret_redaction};
use crate::ai_context_budget::text::{compress, edges, truncate};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Weak};

static PROFILES: LazyLock<Mutex<HashMap<PathBuf, Weak<ToolOutputStore>>>> =
    LazyLock::new(Default::default);

#[derive(Clone)]
pub struct ToolOutputProfile(Arc<ToolOutputStore>);

impl std::fmt::Debug for ToolOutputProfile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ToolOutputProfile")
    }
}

impl ToolOutputProfile {
    pub fn for_profile(root: &Path) -> Self {
        let mut profiles = PROFILES.lock();
        profiles.retain(|_, store| store.strong_count() != 0);
        if let Some(store) = profiles.get(root).and_then(Weak::upgrade) {
            return Self(store);
        }
        let store = Arc::new(ToolOutputStore::with_disk_root(root.join("tool-outputs")));
        profiles.insert(root.to_owned(), Arc::downgrade(&store));
        Self(store)
    }

    pub fn delete_chats<'a>(root: &Path, ids: impl IntoIterator<Item = &'a str>) {
        let store = PROFILES.lock().get(root).and_then(Weak::upgrade);
        let disk_root = root.join("tool-outputs");
        for id in ids {
            if let Some(ref store) = store {
                store.prune_session(id);
            } else {
                remove_chat_disk_dir(&disk_root, id);
            }
        }
    }

    pub fn close_terminal(root: &Path, terminal: &str) {
        let store = PROFILES.lock().get(root).and_then(Weak::upgrade);
        if let Some(store) = store {
            store.prune_terminal_session_everywhere(terminal);
        }
    }

    pub fn turn(&self, chat: &str, limit: usize) -> ToolOutputTurn {
        ToolOutputTurn {
            store: self.0.clone(),
            chat: chat.to_owned(),
            limit: limit.clamp(2_000, 200_000),
            budget: Arc::new(Mutex::new(ReadBudget::new(0))),
        }
    }
}

pub struct ToolOutputTurn {
    store: Arc<ToolOutputStore>,
    chat: String,
    limit: usize,
    budget: Arc<Mutex<ReadBudget>>,
}

struct ReadBudget {
    page: usize,
    used: usize,
}

impl ReadBudget {
    fn new(window: u64) -> Self {
        let page = if window == 0 {
            TOOL_OUTPUT_READ_MAX_CHARS
        } else {
            (window / 5).clamp(512, TOOL_OUTPUT_READ_MAX_CHARS as u64) as usize
        };
        Self { page, used: 0 }
    }
}

// Reads can be queued concurrently and cancelled before the worker runs.
// Reserve up front, then return all unused units when the job is dropped.
struct ReadGrant {
    budget: Arc<Mutex<ReadBudget>>,
    units: usize,
    charged: usize,
}

impl ReadGrant {
    fn charge(&mut self, text: &str) {
        self.charged = text.encode_utf16().take(self.units).count();
    }
}

impl Drop for ReadGrant {
    fn drop(&mut self) {
        self.budget.lock().used -= self.units - self.charged;
    }
}

impl ToolOutputTurn {
    pub(in crate::ai) fn set_read_window(&self, window: u64) {
        self.budget.lock().page = ReadBudget::new(window).page;
    }

    fn reserve(&self, requested: Option<usize>) -> Result<ReadGrant, String> {
        let mut budget = self.budget.lock();
        let total = budget.page * 2;
        let units = requested.unwrap_or(budget.page).clamp(1, budget.page)
            .min(total.saturating_sub(budget.used));
        if units == 0 {
            return Err(format!("Saved-output read budget for this turn ({total} chars) is exhausted. Do not call tool_output_read again in this turn. Use the information already available."));
        }
        budget.used += units;
        Ok(ReadGrant { budget: self.budget.clone(), units, charged: 0 })
    }

    pub(in crate::ai) fn budget_scope(&self) -> (&str, usize) {
        (&self.chat, self.limit)
    }

    #[cfg(test)]
    pub(in crate::ai) fn fit_large_user_input(&self, text: &str) -> String {
        self.store.fit_large_user_input_for_model(&self.chat, text)
    }

    pub(in crate::ai) fn fit_large_user_input_for_budget(
        &self, text: &str, fits: impl Fn(&str) -> bool,
    ) -> Option<String> {
        self.store.fit_large_user_input_for_budget(&self.chat, text, fits)
    }

    pub(crate) fn pending_ids(&self, chat: &str) -> Vec<String> {
        if chat != self.chat {
            return Vec::new();
        }
        self.store
            .list_pending_handles(chat)
            .into_iter()
            .map(|h| h.id)
            .collect()
    }

    pub fn prepare_read(
        &self,
        args: Value,
        check_terminal: impl FnOnce(&str) -> Result<(), String>,
    ) -> Result<Box<dyn FnOnce() -> Value + Send>, String> {
        let mut input: ReadToolOutputInput =
            serde_json::from_value(args).map_err(|_| "Invalid tool_output_read arguments.")?;
        if input.handle_id.is_empty() {
            return Err("A saved-output handle is required.".into());
        }
        let mut grant = self.reserve(input.max_chars)?;
        input.max_chars = Some(grant.units);
        let id: Vec<_> = input.handle_id.encode_utf16().take(121).collect();
        let missing = format!(
            "Handle \"{}\" was not found for this chat session.",
            text(&id[..boundary(&id, 120)])
        );
        let Some(handle) = self.store.get(&self.chat, &input.handle_id) else {
            grant.charge(&missing);
            return Err(missing);
        };
        if let Some(terminal) = handle.session_id.as_deref() {
            check_terminal(terminal)?;
        }
        let store = self.store.clone();
        let chat = self.chat.clone();
        Ok(Box::new(move || {
            let Some(mut result) = store.read_chunk(&chat, &input) else {
                grant.charge(&missing);
                return json!({"ok":false,"error":missing});
            };
            if let Some(error) = result.error {
                grant.charged = grant.units;
                drop(grant);
                return json!({"ok":false,"error":error});
            }
            result.content = secret_redaction::redact_page(&result.content, &chat, grant.units);
            grant.charge(&result.content);
            json!(result)
        }))
    }

    // Exercise the live result boundary from application tests without a provider request.
    #[cfg(feature = "ollama-test")]
    pub fn fit_test_result(&self, name: &str, arguments: &Value, raw: &str) -> String {
        self.fit_result(name, arguments, raw, false)
    }

    pub(in crate::ai) fn fit_result(
        &self,
        name: &str,
        arguments: &Value,
        raw: &str,
        replay: bool,
    ) -> String {
        if matches!(name, "remote_desktop_act" | "remote_desktop_read_screen") {
            return crate::ai::model_tool_result(
                name,
                &netcatty_domain::model_redaction::redact_result(raw),
            );
        }
        let safe = netcatty_domain::model_redaction::redact_result(raw);
        let mut result = match serde_json::from_str::<Value>(&safe) {
            Ok(value @ (Value::Array(_) | Value::Object(_))) => {
                secret_redaction::redact_secrets_in_value_for_model(&value, None)
            }
            _ => {
                let mut text = RedactedModelOutput::from_tool_result(name, raw).0;
                if name != "tool_output_read" || replay {
                    self.fit_field(
                        &mut text,
                        &permission_grants::resolve_capability_id(name),
                        "$",
                        arguments["sessionId"].as_str(),
                        replay,
                    );
                }
                return text;
            }
        };
        if name == "tool_output_read" && !replay {
            // The general result scrubber above may have expanded a compact
            // mask again. Keep the stricter scrubber's output as the source.
            if let Some(masked) = result["content"].as_str() {
                if let Ok(page) = serde_json::from_str::<Value>(raw) {
                    if let Some(content) = page["content"].as_str() {
                        let limit = content.encode_utf16().count();
                        if masked.encode_utf16().count() > limit {
                            result["content"] = secret_redaction::redact_page(masked, "", limit).into();
                        }
                    }
                }
            }
            return result.to_string();
        }
        let terminal = if matches!(name, "terminal_poll" | "terminal_stop") {
            result["sessionId"].as_str()
        } else {
            arguments["sessionId"].as_str().or_else(|| result["sessionId"].as_str())
        }.map(str::to_owned);
        if let Some(output) = result.get("output").and_then(Value::as_str).filter(|s| {
            name == "terminal_poll" && !s.trim().is_empty()
                && result["command"].as_str().is_some_and(crate::ai::is_terminal_monitor)
        }) {
            let mut shortened = false;
            let mut display = compress(output).split('\n').map(|line| {
                if line.encode_utf16().count() > 500 {
                    shortened = true;
                    edges(line, 472, 0, "[... line shortened ...]")
                } else {
                    line.to_owned()
                }
            }).collect::<Vec<_>>().join("\n");
            if display.encode_utf16().count() > 3000 {
                let marker = "\n[... monitor batch shortened ...]";
                display = edges(&display, 3000 - marker.len(), 0, marker);
                shortened = true;
            }
            if shortened {
                let notice = self.notice("terminal.poll.monitor-batch", terminal.as_deref(), output.to_owned(), replay);
                display.push_str(&format!("\n[monitor batch archived before shortening: rawChars={}{notice}]", output.encode_utf16().count()));
            }
            result["output"] = Value::String(display);
        }
        if name == "terminal_execute" && result["stdout"].is_string() {
            self.fit_terminal(&mut result, terminal.as_deref(), replay);
        } else {
            self.fit_fields(
                &mut result,
                &permission_grants::resolve_capability_id(name),
                "",
                terminal.as_deref(),
                replay,
            );
        }
        result.to_string()
    }

    fn notice(
        &self,
        capability: &str,
        terminal: Option<&str>,
        content: String,
        replay: bool,
    ) -> String {
        let handle = if replay {
            let total = content.encode_utf16().count();
            let mut inner = self.store.inner.lock();
            inner.prune_expired((self.store.now)());
            inner
                .lru
                .iter()
                .rev()
                .find(|entry| {
                    entry.handle.chat_session_id == self.chat
                        && entry.handle.capability_id == capability
                        && entry.handle.session_id.as_deref() == terminal
                        && entry.handle.total_chars == total
                        && entry.content.iter().copied().eq(content.encode_utf16())
                })
                .map(|entry| entry.handle.id.clone())
        } else {
            self.store
                .store(StoreToolOutputInput {
                    chat_session_id: self.chat.clone(),
                    capability_id: capability.into(),
                    content: RedactedModelOutput(content),
                    session_id: terminal.map(str::to_owned),
                    #[cfg(test)]
                    preview_chars: None,
                })
                .map(|handle| handle.id)
        };
        let Some(id) = handle else {
            return String::new();
        };
        format!(" handleId={id} restartPersistence=unavailable (read before closing the app)")
    }

    fn fit_terminal(&self, value: &mut Value, terminal: Option<&str>, replay: bool) {
        let stdout = value["stdout"].as_str().unwrap_or_default();
        let stderr = value["stderr"].as_str().unwrap_or_default();
        let command = value["command"].as_str().unwrap_or_default();
        let out = truncate(&compress(stdout), self.limit);
        let err = truncate(&compress(stderr), (self.limit / 2).max(2_000));
        let out_len = stdout.encode_utf16().count();
        let err_len = stderr.encode_utf16().count();
        let shortened =
            out.encode_utf16().count() < out_len || err.encode_utf16().count() < err_len;
        let (out, err) = if shortened {
            let mut full = Vec::new();
            if !command.is_empty() {
                full.push(format!("command: {command}"));
            }
            if !stdout.is_empty() {
                full.push(format!("stdout:\n{stdout}"));
            }
            if !stderr.is_empty() {
                full.push(format!("stderr:\n{stderr}"));
            }
            let suffix = self.notice("terminal.execute", terminal, full.join("\n\n"), replay);
            let session = terminal.unwrap_or("unknown");
            let command = if command.is_empty() {
                String::new()
            } else {
                format!(" command={command}")
            };
            let append = |text: String, stream: &str, len: usize| {
                format!("{text}\n\n[output handle: session={session}{command} {stream}={len} chars truncated for model context{suffix}]")
            };
            (
                append(out, "stdout", out_len),
                if stderr.is_empty() {
                    err
                } else {
                    append(err, "stderr", err_len)
                },
            )
        } else {
            (out, err)
        };
        value["stdout"] = Value::String(out);
        if value.get("stderr").is_some() {
            value["stderr"] = Value::String(err);
        }
    }

    fn fit_fields(
        &self,
        value: &mut Value,
        capability: &str,
        path: &str,
        terminal: Option<&str>,
        replay: bool,
    ) {
        match value {
            Value::String(text) => self.fit_field(text, capability, path, terminal, replay),
            Value::Object(fields) => {
                for (key, field) in fields {
                    let next = if path.is_empty() {
                        key.to_owned()
                    } else {
                        format!("{path}.{key}")
                    };
                    self.fit_fields(field, capability, &next, terminal, replay);
                }
            }
            Value::Array(items) => {
                for (index, item) in items.iter_mut().enumerate() {
                    self.fit_fields(
                        item,
                        capability,
                        &format!("{path}[{index}]"),
                        terminal,
                        replay,
                    );
                }
            }
            _ => {}
        }
    }

    fn fit_field(
        &self,
        text: &mut String,
        capability: &str,
        path: &str,
        terminal: Option<&str>,
        replay: bool,
    ) {
        let total = text.encode_utf16().count();
        let normalize =
            capability.starts_with("terminal.") || capability == "harness.terminal.read_context";
        if total <= self.limit && !normalize {
            return;
        }
        let fitted = truncate(&compress(text), self.limit);
        if total <= self.limit || fitted == *text {
            *text = fitted;
            return;
        }
        let suffix = self.notice(capability, terminal, std::mem::take(text), replay);
        *text = format!("{fitted}\n\n[tool output handle: capability={capability} field={path} chars={total} truncated for model context{suffix}]");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (tempfile::TempDir, ToolOutputProfile) {
        let dir = tempfile::tempdir().unwrap();
        let profile = ToolOutputProfile::for_profile(dir.path());
        (dir, profile)
    }

    fn large() -> String {
        (0..1800).map(|i| format!("line {i} 中文 😀\n")).collect()
    }

    fn id(notice: &str) -> &str {
        notice
            .split_once("handleId=")
            .unwrap()
            .1
            .split_whitespace()
            .next()
            .unwrap()
    }

    #[test]
    fn shortened_monitor_is_readable_only_under_the_real_terminal_and_chat() {
        let (root, profile) = fixture();
        let turn = profile.turn("owner", 12000);
        let body = format!("{}Bearer synthetic-fixture-123456789", large());
        let raw = json!({"sessionId":"actual","jobId":"job-a","command":"tail -f file","output":body}).to_string();
        let fitted = turn.fit_result("terminal_poll", &json!({"sessionId":"spoof"}), &raw, false);
        let value: Value = serde_json::from_str(&fitted).unwrap();
        let display = value["output"].as_str().unwrap();
        assert!(display.contains("monitor batch shortened"));
        assert!(display.encode_utf16().count() < 3300);
        let handle = id(display);
        assert_ne!(handle, "job-a");
        let args = json!({"handleId":handle,"mode":"tail","maxChars":100});
        let read = turn.prepare_read(args.clone(), |sid| {
            assert_eq!(sid, "actual");
            Ok(())
        }).unwrap()();
        assert!(read["content"].as_str().unwrap().contains("[REDACTED]"));
        assert!(!read.to_string().contains("synthetic-fixture"));
        assert!(profile.turn("other", 12000).prepare_read(args.clone(), |_| Ok(())).is_err());
        ToolOutputProfile::close_terminal(root.path(), "actual");
        assert!(turn.prepare_read(args, |_| Ok(())).is_err());
    }

    #[test]
    fn context_budget_announces_only_invisible_live_handles_after_step_zero() {
        use crate::ai::tool_integrity::{ModelMessage, ModelMessageContent};
        use crate::ai_context_budget::Budget;
        let (root, profile) = fixture();
        let turn = profile.turn("owner", 2000);
        let preview = turn.fit_result("snippets_get", &json!({}), &large(), false);
        let ctx = crate::AiContextBudget {
            provider_id: "openai".into(),
            context_window: 8000,
        };
        let mut b = Budget::request(&ctx, Some(1024), 0, "", &[], &[], 2000);
        let user = |s: &str| ModelMessage {
            role: "user".into(),
            content: ModelMessageContent::Text(s.into()),
        };
        let mut m = vec![user(&preview), user("keep")];
        assert_eq!(b.prepare_step(&m, 1, "owner", Some(&turn)).messages, m);
        b.protect_recent = 1;
        b.reserved = b.threshold() - 200;
        assert_eq!(b.prepare_step(&m, 0, "owner", Some(&turn)).messages, m[1..]);
        assert_eq!(b.prepare_step(&m, 1, "other", Some(&turn)).messages, m[1..]);
        let guarded = b.prepare_step(&m, 1, "owner", Some(&turn));
        assert_eq!(
            guarded.messages,
            vec![
                user("keep"),
                user(&format!(
                    "[Tool output handles available: {}]",
                    id(&preview)
                ))
            ]
        );
        assert_eq!(
            b.prepare_step(&guarded.messages, 2, "owner", Some(&turn))
                .messages,
            guarded.messages
        );
        ToolOutputProfile::delete_chats(root.path(), ["owner"]);
        m.remove(0);
        assert_eq!(b.prepare_step(&m, 3, "owner", Some(&turn)).messages, m);
        assert!(turn.store.list_pending_handles("owner").is_empty());
    }

    #[test]
    fn same_profile_reuses_handles_but_chat_and_profile_boundaries_are_enforced() {
        let (root, profile) = fixture();
        let turn = profile.turn("owner", 2000);
        let body = format!("{}Bearer synthetic-fixture-123456789", large());
        let raw = json!({"nested":[{"text":body,"password":"fake-password"}]}).to_string();
        let fitted = turn.fit_result("snippets_get", &json!({}), &raw, false);
        let value: Value = serde_json::from_str(&fitted).unwrap();
        let preview = value["nested"][0]["text"].as_str().unwrap();
        assert!(preview.contains("field=nested[0].text"));
        assert!(preview.contains("restartPersistence=unavailable"));
        assert_eq!(value["nested"][0]["password"], "[REDACTED]");
        assert!(!fitted.contains("synthetic-fixture"));
        assert!(preview.encode_utf16().count() < 2300);
        let args = json!({"handleId":id(preview),"mode":"tail","maxChars":60});
        let second = ToolOutputProfile::for_profile(root.path()).turn("owner", 2000);
        let history = second.fit_result("snippets_get", &json!({}), &raw, true);
        assert_eq!(id(&history), id(preview));
        assert_eq!(second.store.list_pending_handles("owner").len(), 1);
        assert!(!profile
            .turn("foreign", 2000)
            .fit_result("snippets_get", &json!({}), &raw, true)
            .contains("handleId="));
        let read = second.prepare_read(args.clone(), |_| panic!()).unwrap()();
        assert!(read["content"]
            .as_str()
            .unwrap()
            .ends_with("Bearer [REDACTED]"));
        assert!(profile
            .turn("foreign", 2000)
            .prepare_read(args.clone(), |_| Ok(()))
            .is_err());
        assert!(fixture()
            .1
            .turn("owner", 2000)
            .prepare_read(args.clone(), |_| Ok(()))
            .is_err());
        let pending = second.prepare_read(args.clone(), |_| Ok(())).unwrap();
        ToolOutputProfile::delete_chats(root.path(), ["owner"]);
        assert_eq!(pending()["ok"], false);
        assert!(!second
            .fit_result("snippets_get", &json!({}), &raw, true)
            .contains("handleId="));
        assert!(second.prepare_read(args, |_| Ok(())).is_err());
        assert!(!turn
            .fit_result("snippets_get", &json!({}), &raw, false)
            .contains("handleId="));
    }

    #[test]
    fn terminal_close_and_chat_deletion_revoke_different_pending_reads() {
        let (root, profile) = fixture();
        let (_other_root, other) = fixture();
        let pending = |profile: &ToolOutputProfile, chat: &str, terminal: &str| {
            let turn = profile.turn(chat, 4000);
            let raw = json!({"sessionId":terminal,"command":"echo test","stdout":large(),"exitCode":0});
            let fitted = turn.fit_result(
                "terminal_execute",
                &json!({"sessionId":terminal}),
                &raw.to_string(),
                false,
            );
            let value: Value = serde_json::from_str(&fitted).unwrap();
            let handle = id(value["stdout"].as_str().unwrap());
            turn.prepare_read(json!({"handleId":handle,"maxChars":90}), |sid| {
                assert_eq!(sid, terminal);
                Ok(())
            }).unwrap()
        };
        let first = pending(&profile, "a", "left");
        let shared = pending(&profile, "b", "left");
        let deleted = pending(&profile, "a", "right");
        let retained = pending(&profile, "b", "right");
        let isolated = pending(&other, "a", "left");

        ToolOutputProfile::close_terminal(root.path(), "left");
        assert_eq!(first()["ok"], false);
        assert_eq!(shared()["ok"], false);
        assert!(pending(&profile, "a", "right")()["content"].as_str().unwrap().contains("line 0"));
        ToolOutputProfile::delete_chats(root.path(), ["a"]);
        assert_eq!(deleted()["ok"], false);
        for read in [retained, isolated] {
            assert!(read()["content"].as_str().unwrap().contains("line 0"));
        }
    }

    #[test]
    fn terminal_read_checks_scope_and_rechecks_lifetime_after_authorization() {
        let (root, profile) = fixture();
        let turn = profile.turn("a", 4000);
        let raw = json!({"sessionId":"t","command":"echo \"test\"","stdout":large(),"stderr":large(),"exitCode":3}).to_string();
        let value: Value = serde_json::from_str(&turn.fit_result(
            "terminal_execute",
            &json!({"sessionId":"t"}),
            &raw,
            false,
        ))
        .unwrap();
        let stdout = value["stdout"].as_str().unwrap();
        let stderr = value["stderr"].as_str().unwrap();
        assert!(stdout.encode_utf16().count() < 4300);
        assert!(stderr.encode_utf16().count() < 2300);
        assert_eq!(id(stdout), id(stderr));
        assert_eq!(value["exitCode"], 3);
        let args = json!({"handleId":id(stdout),"maxChars":90});
        assert!(turn
            .prepare_read(args.clone(), |sid| {
                assert_eq!(sid, "t");
                Err("scope".into())
            })
            .is_err());
        let approved = turn.prepare_read(args.clone(), |_| Ok(())).unwrap()();
        assert!(approved["content"]
            .as_str()
            .unwrap()
            .starts_with("command: echo \"test\"\n\nstdout:\n"));
        let pending = turn.prepare_read(args.clone(), |_| Ok(())).unwrap();
        ToolOutputProfile::close_terminal(root.path(), "t");
        assert_eq!(pending()["ok"], false);
        assert!(turn.prepare_read(args, |_| Ok(())).is_err());
        assert!(!turn
            .fit_result("terminal_execute", &json!({}), &raw, false)
            .contains("handleId="));
    }

    #[test]
    fn turn_budget_charges_actual_utf16_units_including_short_errors_and_resets() {
        let (_root, profile) = fixture();
        let turn = profile.turn("a", 2000);
        let raw = json!({"text":large()}).to_string();
        let fitted = turn.fit_result("vault_notes_get", &json!({}), &raw, false);
        let args = json!({"handleId":id(&fitted),"mode":"range","maxChars":99000});
        let first = turn.prepare_read(args.clone(), |_| Ok(())).unwrap()();
        assert!(first["content"].as_str().unwrap().encode_utf16().count() <= 12000);
        assert!(first["content"].as_str().unwrap().len() > 12000);
        assert!(turn
            .prepare_read(json!({"handleId":"missing","maxChars":100}), |_| Ok(()))
            .is_err());
        let next = turn
            .prepare_read(
                json!({"handleId":id(&fitted),"mode":"range","offset":first["nextOffset"]}),
                |_| Ok(()),
            )
            .unwrap()();
        assert_eq!(next["startOffset"], first["nextOffset"]);
        let error = "Handle \"missing\" was not found for this chat session.";
        let available = 24000 - first["content"].as_str().unwrap().encode_utf16().count() - error.len();
        let charged = next["content"].as_str().unwrap().encode_utf16().count();
        assert!((available - 1..=available).contains(&charged));
        if charged < available {
            let _ = turn.prepare_read(args.clone(), |_| Ok(())).unwrap()();
        }
        assert!(turn
            .prepare_read(args.clone(), |_| Ok(()))
            .err()
            .unwrap()
            .contains("24000"));
        assert!(profile
            .turn("a", 2000)
            .prepare_read(args, |_| Ok(()))
            .is_ok());
        let readback = turn.fit_result("tool_output_read", &json!({}), &first.to_string(), false);
        assert_eq!(
            serde_json::from_str::<Value>(&readback).unwrap()["content"],
            first["content"]
        );
        assert_eq!(turn.store.list_pending_handles("a").len(), 1);
    }

    #[test]
    fn replay_and_remote_desktop_never_create_live_handles() {
        let (_root, profile) = fixture();
        let turn = profile.turn("a", 2000);
        let raw = json!({"content":large(),"token":"mock-only-value"}).to_string();
        for tool in ["snippets_get", "tool_output_read"] {
            let replay = turn.fit_result(tool, &json!({}), &raw, true);
            assert!(!replay.contains("mock-only-value"));
            assert!(!replay.contains("handleId="));
            assert!(replay.encode_utf16().count() < 2600);
        }
        for tool in ["remote_desktop_read_screen", "remote_desktop_act"] {
            let out = turn.fit_result(tool, &json!({}), &raw, false);
            assert!(out.encode_utf16().count() > 24000);
            assert!(!out.contains("mock-only-value"));
        }
        assert!(turn.store.list_pending_handles("a").is_empty());
    }

    #[test]
    fn compact_mask_preserves_page_suffix_and_raw_cursor_through_result_fitting() {
        let (_root, profile) = fixture();
        let turn = profile.turn("owner", 2000);
        let first = "password=x;first line";
        let last = " token=y;last line";
        let handle = turn.store.store(StoreToolOutputInput {
            chat_session_id: "owner".into(),
            capability_id: "test".into(),
            content: RedactedModelOutput(format!("{first}{last}")),
            session_id: None,
            #[cfg(test)]
            preview_chars: None,
        }).unwrap();
        let mut offset = 0;
        for (raw, expected, more) in [(first, "password=*;first line", true), (last, " token=*;last line", false)] {
            let args = json!({"handleId":handle.id,"mode":"range","maxChars":first.len(),"offset":offset});
            let page = turn.prepare_read(args.clone(), |_| Ok(())).unwrap()();
            assert_eq!(page["content"], expected);
            offset += raw.len();
            assert_eq!(page["nextOffset"], offset);
            assert_eq!(page["hasMore"], more);
            let fitted = turn.fit_result("tool_output_read", &args, &page.to_string(), false);
            assert_eq!(serde_json::from_str::<Value>(&fitted).unwrap()["content"], expected);
        }
        assert_eq!(secret_redaction::redact_page("pwd='';token=x;猫", "owner", 16), "pwd='';token=*;猫");
    }

    #[test]
    fn ten_k_window_reserves_parallel_pages_and_refunds_cancelled_or_short_reads() {
        let (_root, profile) = fixture();
        let turn = profile.turn("a", 2000);
        turn.set_read_window(10_000);
        let raw = json!({"text":"系统架构设计文档章节内容".repeat(2000)}).to_string();
        let fitted = turn.fit_result("vault_notes_get", &json!({}), &raw, false);
        let args = json!({"handleId":id(&fitted),"mode":"range","maxChars":12000});
        let pending = turn.prepare_read(args.clone(), |_| Ok(())).unwrap();
        let second = turn.prepare_read(args.clone(), |_| Ok(())).unwrap();
        assert!(turn.prepare_read(args.clone(), |_| Ok(())).is_err());
        drop(pending);
        assert_eq!(second()["content"].as_str().unwrap().chars().count(), 2000);
        for _ in 0..5 {
            let miss = turn.prepare_read(json!({"handleId":id(&fitted), "mode":"search", "query":"absent"}), |_| Ok(())).unwrap()();
            assert_eq!(miss["content"], "No matches found.");
        }
        let rest = turn.prepare_read(args.clone(), |_| Ok(())).unwrap()();
        assert_eq!(rest["content"].as_str().unwrap().chars().count(), 2000 - 5 * "No matches found.".len());
        let exhausted = turn.prepare_read(args, |_| Ok(())).err().unwrap();
        assert!(exhausted.contains("4000") && exhausted.contains("Do not call"));
    }

    #[test]
    fn partial_grant_cannot_overrun_the_turn_at_a_surrogate_boundary() {
        let (_root, profile) = fixture();
        let turn = profile.turn("owner", 2000);
        let raw = json!({"text":format!("a😀b{}",large())}).to_string();
        let fitted = turn.fit_result("vault_notes_get", &json!({}), &raw, false);
        let args = json!({"handleId":id(&fitted),"mode":"range","offset":2});
        turn.budget.lock().used = TOOL_OUTPUT_READ_MAX_CHARS * 2 - 2;
        let page = turn.prepare_read(args.clone(), |_| Ok(())).unwrap()();
        assert_eq!(page["content"], "😀");
        assert_eq!(page["nextOffset"], 3);
        assert!(turn.prepare_read(args, |_| Ok(())).is_err());
    }

    #[test]
    fn ai09_large_user_input_spill_disk_persistence_and_delete_chats() {
        let dir = tempfile::tempdir().unwrap();
        let big = format!(
            "{}MIDDLE_MARKER_9999{}",
            "H".repeat(15_000),
            "T".repeat(15_000)
        );
        let handle_id = {
            let profile = ToolOutputProfile::for_profile(dir.path());
            let turn = profile.turn("chat-persist-1", 24_000);
            let model_text = turn.fit_large_user_input(&big);
            assert!(model_text.len() < big.len());
            assert!(model_text.contains("tool_output_read"));
            assert!(!model_text.contains("MIDDLE_MARKER_9999"));
            let marker = "handle \"";
            let start = model_text.find(marker).unwrap() + marker.len();
            let end = model_text[start..].find('"').unwrap() + start;
            let hid = model_text[start..end].to_string();
            assert!(hid.starts_with("user-input-"));
            // Deterministic on repeat
            let repeat = turn.fit_large_user_input(&big);
            assert!(repeat.contains(&hid));
            hid
        };
        // Profile dropped -> reopening fresh ToolOutputProfile restores handle from disk!
        let reopened = ToolOutputProfile::for_profile(dir.path());
        let turn2 = reopened.turn("chat-persist-1", 24_000);
        let read = turn2
            .prepare_read(
                json!({ "handleId": handle_id, "mode": "search", "query": "MIDDLE_MARKER_9999" }),
                |_| Ok(()),
            )
            .expect("restored handle must be readable after restart")();
        assert!(read["content"].as_str().unwrap().contains("MIDDLE_MARKER_9999"));

        // delete_chats cleans up the disk directory
        let chat_dir = dir.path().join("tool-outputs").join("chat-persist-1");
        assert!(chat_dir.exists());
        ToolOutputProfile::delete_chats(dir.path(), ["chat-persist-1"]);
        assert!(!chat_dir.exists());
    }
}
