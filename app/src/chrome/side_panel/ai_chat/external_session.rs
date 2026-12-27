//! Electron-compatible, local-only external agent session provenance.
use super::*;
use netcatty_domain::sdk_session_identity::{
    encode_sdk_session_identity, parse_sdk_session_identity, SDK_SESSION_ID_PREFIX,
};
use netcatty_transport::external_agent::ExternalAgentKind;

/// Only a matching, in-process privacy session can vouch for a prior turn.
pub(super) struct WarmThread {
    value: String,
    private: bool,
}

pub(super) struct Identity {
    runtime: &'static str,
    path: String,
    allow_legacy: bool,
    backend: String,
    auth: Option<&'static str>,
    cli_mode: Option<&'static str>,
    replay_cold: bool,
    pub(super) acp: bool,
}

impl ExternalAgentLaunch {
    // Only the managed 1.x CLI may switch from ACP to the interactive local server.
    pub(super) fn opencode_server(&self) -> bool {
        self.kind == ExternalAgentKind::OpenCode && self.allow_native_questions
            && self.agent_id == "discovered_opencode" && self.args == ["acp"]
            && self.configured_command && std::path::Path::new(&self.command).is_absolute()
    }

    pub(super) fn session_identity(&self, mode: TransportPermissionMode) -> Identity {
        use ExternalAgentKind::*;
        let acp = !self.opencode_server() && !matches!(
            self.kind,
            CodexSdk | CodexAppServer | ClaudeCode | GrokStreaming
        );
        let (backend, runtime) = match self.kind {
            CodexSdk => ("codex", "sdk"),
            CodexAppServer => ("codex", "app-server"),
            ClaudeCode => ("claude", "sdk"),
            GrokStreaming => ("grok", "streaming-json"),
            // Electron's Antigravity SDK adapter itself speaks ACP.
            Agy => ("agy", "sdk"),
            OpenCode if self.opencode_server() => ("opencode", "sdk"),
            kind => (kind.runtime_id(), "acp"),
        };
        let mut backend = backend.to_owned();
        if acp && (self.kind == Acp || self.args != self.kind.default_acp_args()) {
            // Custom ACP profiles may share a binary. Never persist argv,
            // which can include credentials, in session provenance.
            use sha2::{Digest, Sha256};
            // Retain the third (legacy headless) field for stored ACP hashes.
            let profile = serde_json::to_vec(&(&self.agent_id, &self.args, false))
                .expect("serializable ACP profile");
            backend = format!("{backend}-{:x}", Sha256::digest(profile));
        }
        let auth = (self.kind == Cursor).then_some(if self.cursor_cli {
            "cli-login"
        } else {
            "api-key"
        });
        let cli_mode =
            (auth == Some("cli-login")).then_some(if mode == TransportPermissionMode::Observer {
                "ask"
            } else {
                "agent"
            });
        Identity {
            runtime,
            path: self.command.clone(),
            allow_legacy: matches!(self.kind, CodexSdk | ClaudeCode)
                && !self.configured_command
                && self
                    .agent_id
                    .strip_prefix("discovered_")
                    .unwrap_or(&self.agent_id)
                    == backend,
            backend,
            auth,
            cli_mode,
            acp,
            replay_cold: matches!(self.kind, CodexSdk | ClaudeCode),
        }
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 512
        && !id.starts_with('-')
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
}

impl Identity {
    // Bind native threads to the local profile revision, never its credentials.
    pub(super) fn with_local_profile(mut self, revision: Option<uuid::Uuid>) -> Self {
        if let Some(revision) = revision {
            self.backend = format!("{}-{revision}", self.backend);
            self.allow_legacy = false;
        }
        self
    }
    fn valid_native_id(&self, id: &str) -> bool {
        if self.acp {
            // ACP IDs are opaque JSON strings. They are never CLI arguments.
            !id.trim().is_empty() && id.len() <= 4096 && !id.chars().any(char::is_control)
        } else {
            valid_id(id)
        }
    }
    fn decode(&self, raw: &str) -> Option<String> {
        if !raw.starts_with(SDK_SESSION_ID_PREFIX) {
            return (self.allow_legacy && valid_id(raw)).then(|| raw.into());
        }
        let data = parse_sdk_session_identity(Some(raw))?;
        let id = data["id"].as_str()?;
        (self.valid_native_id(id)
            && data["backend"] == self.backend
            && data["runtime"] == self.runtime
            && data["binPath"] == self.path
            && data["authMode"].as_str() == self.auth
            && data["cliMode"].as_str() == self.cli_mode)
            .then(|| id.into())
    }
}

impl LiveAiPanelRuntime {
    pub(super) fn external_resume(&self, identity: &Identity) -> (Option<String>, bool) {
        let Some(row) = self.active_record() else {
            return (None, true);
        };
        let Some(raw) = row["externalSessionId"].as_str() else {
            return (None, true);
        };
        let Some(id) = identity.decode(raw) else {
            return (None, true);
        };
        let warm = self
            .active_session_id
            .as_ref()
            .and_then(|key| self.external_threads.get(key))
            .is_some_and(|thread| thread.value == raw);
        // Claude and Codex SDK receive bridge history on a cold resume.
        (Some(id), identity.replay_cold && !warm)
    }

    pub(super) fn safe_external_resume(
        &mut self,
        chat: &str,
        identity: &Identity,
        id: &str,
        private: bool,
    ) -> bool {
        let Some(thread) = self.external_threads.get_mut(chat) else {
            return !private;
        };
        if !private {
            // A subsequent public turn may add unmasked data to the native thread.
            thread.private = false;
            return true;
        }
        thread.private && identity.decode(&thread.value).as_deref() == Some(id)
    }

    pub(super) fn record_external_thread(
        &mut self,
        chat: &str,
        message: &str,
        identity: &Identity,
        id: &str,
        private: bool,
    ) {
        if !identity.valid_native_id(id) {
            return;
        }
        let Some(session) = Arc::make_mut(&mut self.sessions)
            .iter_mut()
            .find(|s| s.id == chat)
        else {
            return;
        };
        if !session
            .messages
            .last()
            .is_some_and(|m| m.id == message && m.streaming)
        {
            return;
        }
        let encoded = encode_sdk_session_identity(
            id,
            Some(&identity.backend),
            Some(&identity.path),
            Some(identity.runtime),
            identity.auth,
            identity.cli_mode,
        );
        self.external_threads.insert(
            chat.into(),
            WarmThread {
                value: encoded.clone(),
                private,
            },
        );
        if session.source.is_none() {
            session.source = Some(Arc::new(session.record(&self.scope)));
        }
        let source = Arc::make_mut(session.source.as_mut().unwrap());
        if source["externalSessionId"] == encoded {
            return;
        }
        source["externalSessionId"] = encoded.into();
        if let Some(store) = &self.history_store {
            if let Err(error) = session.save(
                store,
                &self.scope,
                self.settings_dir.as_deref(),
                &self.recovery,
            ) {
                self.panel_command_note = Some(error);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn codex_identity(runtime: &'static str, path: &str, allow_legacy: bool) -> Identity {
        Identity {
            runtime,
            path: path.into(),
            backend: "codex".into(),
            allow_legacy,
            auth: None,
            cli_mode: None,
            acp: false,
            replay_cold: runtime == "sdk",
        }
    }

    #[::core::prelude::v1::test]
    fn codex_session_isolates_runtime_path_and_stale_callbacks() {
        let mut rt = LiveAiPanelRuntime::default();
        let mut session = LiveChatSession::from_record(
            json!({"id":"chat","agentId":"discovered_codex","messages":[]}),
        )
        .unwrap();
        session.messages.push(LiveChatMessage {
            streaming: true,
            ..LiveChatMessage::new(AiMessageRole::Assistant, "reply".into(), String::new())
        });
        rt.sessions = Arc::new(vec![session]);
        rt.active_session_id = Some("chat".into());
        let sdk = codex_identity("sdk", "/cli", true);
        let app = codex_identity("app-server", "/cli", false);
        let other = codex_identity("sdk", "/other", false);
        rt.record_external_thread("chat", "stale", &sdk, "thread", true);
        assert_eq!(rt.external_resume(&sdk), (None, true));
        rt.record_external_thread("chat", "reply", &sdk, "thread", true);
        assert_eq!(rt.external_resume(&sdk), (Some("thread".into()), false));
        assert!(rt.safe_external_resume("chat", &sdk, "thread", true));
        assert!(!rt.safe_external_resume("chat", &app, "thread", true));
        assert!(rt.safe_external_resume("chat", &sdk, "thread", false));
        assert!(!rt.safe_external_resume("chat", &sdk, "thread", true));
        assert_eq!(rt.external_resume(&app), (None, true));
        assert_eq!(rt.external_resume(&other), (None, true));
        rt.external_threads.clear();
        assert_eq!(rt.external_resume(&sdk), (Some("thread".into()), true));
        assert!(!rt.safe_external_resume("chat", &sdk, "thread", true));
        rt.record_external_thread("chat", "reply", &app, "server", false);
        rt.external_threads.clear();
        assert_eq!(rt.external_resume(&app), (Some("server".into()), false));
        assert_eq!(rt.external_resume(&sdk), (None, true));
        assert_eq!(sdk.decode("raw"), Some("raw".into()));
        for raw in [
            "--last",
            "bad id",
            "netcatty-sdk-session:%zz",
            &encode_sdk_session_identity(
                "id",
                Some("claude"),
                Some("/cli"),
                Some("sdk"),
                None,
                None,
            ),
        ] {
            assert!(sdk.decode(raw).is_none());
        }
        assert!(app.decode("raw").is_none());
        assert!(other.decode("raw").is_none());
    }

    #[::core::prelude::v1::test]
    fn codex_session_round_trips_discovered_agent_and_local_thread() {
        let dir = tempfile::tempdir().unwrap();
        let mut rt = LiveAiPanelRuntime::default();
        rt.history_store = Some(ChatSessionStore::new(dir.path().into()));
        rt.scope = ChatScope::from_tab("local");
        rt.selected_agent_id = Some("discovered_codex".into());
        rt.reply.messages.push(LiveChatMessage::new(
            AiMessageRole::User,
            "user".into(),
            "hello".into(),
        ));
        rt.reply.messages.push(LiveChatMessage {
            streaming: true,
            ..LiveChatMessage::new(AiMessageRole::Assistant, "answer".into(), String::new())
        });
        assert!(rt.sync_active_session_snapshot(AiAgentKind::Codex));
        let chat = rt.active_session_id.clone().unwrap();
        let identity = codex_identity("app-server", "/mock", false);
        rt.record_external_thread(&chat, "answer", &identity, "local-id", false);
        let mut rows = ChatSessionStore::new(dir.path().into()).read().unwrap();
        assert_eq!(rows.len(), 1);
        let row = rows.pop().unwrap();
        assert_eq!(row["agentId"], "discovered_codex");
        assert_eq!(
            identity.decode(row["externalSessionId"].as_str().unwrap()),
            Some("local-id".into())
        );
        assert!(!row["messages"].to_string().contains("local-id"));
    }

    #[::core::prelude::v1::test]
    fn external_session_resumes_claude_and_acp_only_in_matching_profile() {
        use TransportPermissionMode::*;
        for (agent, backend, runtime, cold_replay) in [
            ("discovered_claude", "claude", "sdk", true),
            ("discovered_agy", "agy", "sdk", false),
            ("discovered_grok", "grok", "acp", false),
            ("discovered_cursor", "cursor", "acp", false),
            ("custom-acp", "acp", "acp", false),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let mut rt = LiveAiPanelRuntime::default();
            rt.history_store = Some(ChatSessionStore::new(dir.path().into()));
            rt.scope = ChatScope::from_tab("local");
            rt.selected_agent_id = Some(agent.into());
            rt.external_agent_info = vec![
                json!({"id":agent,"sdkBackend":backend,"command":"/bin/sh","enabled":true,"env":{"NETCATTY_CURSOR_AUTH_MODE":"cli-login"}}),
            ];
            let (kind, _) = rt.visible_agent(AiAgentKind::Catty);
            let mut launch = rt.resolve_external_agent_launch(kind).unwrap();
            if backend == "acp" {
                launch.args = vec!["--profile".into(), "synthetic-secret".into()];
            }
            let identity = launch.session_identity(Observer);
            assert_eq!(
                identity.valid_native_id("session:abc/1"),
                backend != "claude"
            );
            assert!(!identity.valid_native_id("broken\nid"));
            rt.reply.messages.push(LiveChatMessage::new(
                AiMessageRole::User,
                "u".into(),
                "hello".into(),
            ));
            rt.reply.messages.push(LiveChatMessage {
                streaming: true,
                ..LiveChatMessage::new(AiMessageRole::Assistant, "a".into(), String::new())
            });
            assert!(rt.sync_active_session_snapshot(kind));
            let chat = rt.active_session_id.clone().unwrap();
            rt.record_external_thread(&chat, "a", &identity, "thread", true);
            rt.record_external_thread(&chat, "stale", &identity, "wrong", false);
            assert_eq!(
                rt.external_resume(&identity),
                (Some("thread".into()), false)
            );
            assert!(rt.safe_external_resume(&chat, &identity, "thread", true));
            let row = ChatSessionStore::new(dir.path().into())
                .read()
                .unwrap()
                .remove(0);
            assert_eq!(row["agentId"], agent);
            assert!(!row.to_string().contains("synthetic-secret"));
            assert!(!row["messages"].to_string().contains("thread"));
            let encoded = parse_sdk_session_identity(row["externalSessionId"].as_str()).unwrap();
            assert_eq!(encoded["runtime"], runtime);
            if backend != "acp" {
                assert_eq!(encoded["backend"], backend);
            }
            let mut reopened = LiveAiPanelRuntime::default();
            reopened.sessions = Arc::new(vec![LiveChatSession::from_record(row).unwrap()]);
            reopened.active_session_id = Some(chat.clone());
            assert_eq!(
                reopened.external_resume(&identity),
                (Some("thread".into()), cold_replay)
            );
            assert!(!reopened.safe_external_resume(&chat, &identity, "thread", true));
            let mismatch = |other: &ExternalAgentLaunch, mode| {
                assert_eq!(
                    reopened.external_resume(&other.session_identity(mode)),
                    (None, true)
                )
            };
            if backend == "claude" {
                let profile = uuid::Uuid::new_v4();
                let configured = launch.session_identity(Observer).with_local_profile(Some(profile));
                assert_eq!(reopened.external_resume(&configured), (None, true));
                let encoded = encode_sdk_session_identity(
                    "thread", Some(&configured.backend), Some(&configured.path), Some("sdk"), None, None,
                );
                assert_eq!(configured.decode(&encoded).as_deref(), Some("thread"));
                let changed = launch.session_identity(Observer).with_local_profile(Some(uuid::Uuid::new_v4()));
                assert!(changed.decode(&encoded).is_none());
            }
            if backend == "cursor" {
                mismatch(&launch, Confirm);
                launch.cursor_cli = false;
                mismatch(&launch, Observer);
            }
            if backend == "grok" {
                launch.kind = ExternalAgentKind::GrokStreaming;
                mismatch(&launch, Observer);
            }
            if backend == "acp" {
                launch.args.push("other".into());
                mismatch(&launch, Observer);
            }
            launch.command = "/other".into();
            mismatch(&launch, Observer);
        }
    }

    #[::core::prelude::v1::test]
    fn grok_runtime_settings_override_legacy_env_and_isolate_native_threads() {
        let mut rt = LiveAiPanelRuntime::default();
        rt.selected_agent_id = Some("discovered_grok".into());
        rt.external_agent_info = vec![
            json!({"id":"discovered_grok","sdkBackend":"grok","command":"/bin/sh","env":{"NETCATTY_GROK_RUNTIME":"headless"}}),
        ];
        let resolve = |rt: &LiveAiPanelRuntime| {
            rt.resolve_external_agent_launch(AiAgentKind::Codex)
                .unwrap()
        };
        assert_eq!(resolve(&rt).kind, ExternalAgentKind::GrokStreaming);
        rt.external_agent_info[0]["grokRuntime"] = json!("acp");
        let acp = resolve(&rt);
        assert_eq!(acp.kind, ExternalAgentKind::Grok);
        assert_eq!(acp.args, ["--no-auto-update", "agent", "stdio"]);
        rt.external_agent_info[0]["grokRuntime"] = json!("streaming-json");
        let cli = resolve(&rt);
        assert_eq!(cli.kind, ExternalAgentKind::GrokStreaming);
        let thread = encode_sdk_session_identity(
            "test-thread",
            Some("grok"),
            Some("/bin/sh"),
            Some("streaming-json"),
            None,
            None,
        );
        let session=LiveChatSession::from_record(json!({"id":"chat","agentId":"discovered_grok","externalSessionId":thread,"messages":[]})).unwrap();
        rt.sessions = Arc::new(vec![session]);
        rt.active_session_id = Some("chat".into());
        let identity = cli.session_identity(TransportPermissionMode::Observer);
        assert!(!identity.acp);
        assert_eq!(
            rt.external_resume(&identity),
            (Some("test-thread".into()), false)
        );
        assert_eq!(
            rt.external_resume(&acp.session_identity(TransportPermissionMode::Observer)),
            (None, true)
        );
        assert!(!rt.safe_external_resume("chat", &identity, "test-thread", true));
    }

    #[cfg(unix)]
    #[::core::prelude::v1::test]
    fn opencode_questions_require_managed_v1_and_isolate_acp_sessions() {
        let mut rt = LiveAiPanelRuntime::default();
        rt.selected_agent_id=Some("discovered_opencode".into());
        rt.external_agent_info=vec![json!({
            "id":"discovered_opencode","command":"/bin/sh","sdkBackend":"opencode","enabled":true,
            "allowNativeUserQuestions":true,"cliVersion":"fixture 1.17.9"
        })];
        let resolve=|rt:&LiveAiPanelRuntime| rt.resolve_external_agent_launch(AiAgentKind::Codex).unwrap();
        let launch=resolve(&rt);
        assert!(launch.opencode_server());
        let saved=encode_sdk_session_identity("session_42",Some("opencode"),Some("/bin/sh"),Some("sdk"),None,None);
        let identity=launch.session_identity(TransportPermissionMode::Observer);
        assert!(!identity.acp);
        assert_eq!(identity.decode(&saved).as_deref(),Some("session_42"));
        for (field,value) in [("allowNativeUserQuestions",json!(false)), ("cliVersion",json!("2.0.1")),
            ("cliVersion",serde_json::Value::Null),("acpArgs",json!(["custom"]))]{
            let old=rt.external_agent_info[0][field].take();
            rt.external_agent_info[0][field]=value;
            let acp=resolve(&rt).session_identity(TransportPermissionMode::Observer);
            assert!(acp.acp);
            assert!(acp.decode(&saved).is_none());
            rt.external_agent_info[0][field]=old;
        }
        rt.selected_agent_id=Some("custom".into());
        rt.external_agent_info[0]["id"]=json!("custom");
        assert!(!resolve(&rt).opencode_server());
    }
}
