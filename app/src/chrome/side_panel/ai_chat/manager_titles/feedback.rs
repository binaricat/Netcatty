//! Last batch is shared by the profile's chat sidebars. No messages, credentials
//! or provider error bodies live here. Mounted panels have private batches.
use super::*;
use crate::runtime::vault_runtime::chat_sessions::TitleChange;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Status {
    Queued,
    Running,
    Updated,
    Unchanged,
    Skipped(&'static str),
    Failed(&'static str),
}

impl Status {
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Updated => "updated",
            Self::Unchanged => "unchanged",
            Self::Skipped(_) => "skipped",
            Self::Failed(_) => "failed",
        }
    }
    pub(crate) fn pending(self) -> bool {
        matches!(self, Self::Queued | Self::Running)
    }
    pub(super) fn outcome(result: Result<TitleChange, String>) -> Self {
        match result {
            Ok(TitleChange::Updated) => Self::Updated,
            Ok(TitleChange::Unchanged) => Self::Unchanged,
            Ok(TitleChange::Changed) => Self::Skipped("changed"),
            Ok(TitleChange::Missing) => Self::Skipped("missing"),
            Err(error) => {
                let s = error.to_ascii_lowercase();
                let code = |n| {
                    s.split(|c: char| !c.is_ascii_alphanumeric())
                        .any(|x| x == n)
                };
                let reason = if code("429")
                    || s.contains("too many requests")
                    || ["rate limit", "rate_limit", "ratelimit", "rate-limit"]
                        .iter()
                        .any(|k| s.contains(k))
                {
                    "rateLimited"
                } else if code("408")
                    || code("504")
                    || s.contains("timeout")
                    || s.contains("timed out")
                    || s.contains("deadline exceeded")
                {
                    "timedOut"
                } else if code("401")
                    || code("403")
                    || s.contains("unauthorized")
                    || s.contains("invalid api key")
                {
                    "authentication"
                } else if s == "model returned an empty title" {
                    "emptyResponse"
                } else {
                    "requestFailed"
                };
                Self::Failed(reason)
            }
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct Batch {
    pub(crate) order: Vec<String>,
    pub(crate) rows: HashMap<String, Status>,
}
impl Batch {
    pub(crate) fn busy(&self) -> bool {
        self.rows.values().any(|s| s.pending())
    }
    pub(crate) fn failures(&self) -> Vec<String> {
        self.order
            .iter()
            .filter(|id| matches!(self.rows.get(*id), Some(Status::Failed(_))))
            .cloned()
            .collect()
    }
}

pub(crate) type SharedBatch = Arc<Mutex<Batch>>;
#[derive(Default)]
struct ProfileBatches(HashMap<std::path::PathBuf, SharedBatch>);
impl Global for ProfileBatches {}

pub(crate) fn batch(
    state: &AiChatPanelState,
    panel: &LiveAiPanelRuntime,
    cx: &mut App,
) -> SharedBatch {
    if state.plugin.is_none() {
        if let Some(dir) = state.settings_dir.as_ref() {
            if let Some(current) = cx.try_global::<ProfileBatches>().and_then(|b| b.0.get(dir)) {
                return current.clone();
            }
            if !cx.has_global::<ProfileBatches>() {
                cx.set_global(ProfileBatches::default());
            }
            return cx
                .global_mut::<ProfileBatches>()
                .0
                .entry(dir.clone())
                .or_default()
                .clone();
        }
    }
    panel.manager.local_batch.get_or_init(Default::default).clone()
}

#[derive(Clone)]
pub(crate) struct Confirmation {
    pub(crate) ids: Vec<String>,
    pub(crate) approvals: HashMap<String, (String, i64)>,
    pub(crate) bulk: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn placeholder_text_can_be_user_chosen_and_only_an_empty_undo_resets_it() {
        let mut p = LiveAiPanelRuntime::default();
        let row = serde_json::json!({
            "id":"manual", "title":"New Chat","userTitleUpdatedAt":10,"agentId":"catty",
            "scope":{"type":"global"},"messages":[]
        });
        p.active_session_id = Some("manual".into());
        Arc::make_mut(&mut p.sessions).push(LiveChatSession::from_record(row.clone()).unwrap());
        p.reply.messages.push(LiveChatMessage::new(
            AiMessageRole::User,
            "m".into(),
            "Hello".into(),
        ));
        assert!(p.sync_active_session_snapshot(AiAgentKind::Catty));
        assert_eq!(p.sessions[0].title, "New Chat");
        for n in [1, 2] {
            let mut p = LiveAiPanelRuntime::default();
            let mut record = row.clone();
            record["titleSource"] = "manual".into();
            record["messages"] = (0..n)
                .map(|i| {
                    serde_json::json!({
                        "id":format!("u{i}"),"role":"user","content":"Draft","timestamp":i
                    })
                })
                .collect::<Vec<_>>()
                .into();
            Arc::make_mut(&mut p.sessions).push(LiveChatSession::from_record(record).unwrap());
            p.active_session_id = Some("manual".into());
            p.undo_last_turn().unwrap();
            let branch = p.active_record().unwrap();
            assert_eq!(
                branch["userTitleUpdatedAt"].as_i64(),
                (n == 2).then_some(10)
            );
            assert_eq!(branch["titleSource"] == "manual", n == 2);
        }
    }

    #[::core::prelude::v1::test]
    fn status_categories_never_forward_provider_error_bodies() {
        for (error, reason) in [
            ("HTTP 429: limit", "rateLimited"),
            ("Too many requests", "rateLimited"),
            ("server timed out", "timedOut"),
            ("504 Gateway Timeout", "timedOut"),
            ("Unauthorized", "authentication"),
            ("invalid API key", "authentication"),
            ("Model returned an empty title", "emptyResponse"),
            ("request id 40183014, private diagnostic", "requestFailed"),
        ] {
            assert_eq!(Status::outcome(Err(error.into())), Status::Failed(reason));
        }
        let batch = Batch {
            order: vec!["first".into(), "second".into(), "third".into()],
            rows: HashMap::from([
                ("third".into(), Status::Failed("timedOut")),
                ("first".into(), Status::Failed("rateLimited")),
                ("second".into(), Status::Skipped("protected")),
            ]),
        };
        assert!(!batch.busy());
        assert_eq!(batch.failures(), ["first", "third"]);
    }

    #[::core::prelude::v1::test]
    fn imported_user_title_and_same_text_rename_require_current_approval() {
        use crate::runtime::vault_runtime::chat_sessions::{
            ChatSessionStore, protected_title_version,
        };
        let dir = tempfile::tempdir().unwrap();
        let store = ChatSessionStore::new(dir.path().into());
        store
            .save(
                serde_json::json!({
                    "id":"locked","title":"New Chat","messages":[],"scope":{"type":"global"},
                    "userTitleUpdatedAt":10,"titleUpdatedAt":10
                }),
                None,
            )
            .unwrap();
        assert!(
            !store
                .promote_opening_title("locked", "New Chat", "Suggested")
                .unwrap()
        );
        store.rename("locked", "New Chat").unwrap();
        let current = store.read().unwrap().remove(0);
        let version = protected_title_version(&current).unwrap();
        assert!(version > 10);
        assert_eq!(
            store
                .apply_generated_title("locked", "New Chat", Some(10), "Stale")
                .unwrap(),
            TitleChange::Changed
        );
        assert_eq!(
            store
                .apply_generated_title("locked", "New Chat", Some(version), "Approved")
                .unwrap(),
            TitleChange::Updated
        );
        let next = store.read().unwrap().remove(0);
        assert_eq!(next["title"], "Approved");
        assert!(protected_title_version(&next).unwrap() > version);
        assert!(next["titleUpdatedAt"].as_i64() > current["titleUpdatedAt"].as_i64());
    }
}
