//! Per-turn bridge for the shared Catty panel. The view lease, not a tool
//! name or saved chat, authorizes access to one running plugin.
use netcatty_transport::{
    ai::{
        system_prompt::{PluginContextInfo, PluginContextTool},
        ToolExecutorFn,
    },
    plugin_host::{
        ai_broker::{PluginAiSidebarSnapshot, PluginAiToolSpec},
        SidebarTools,
    },
    types::AiToolSpec,
};
use serde_json::Value;
use std::sync::Arc;

const UNAVAILABLE: &str = "Plugin tool is no longer available";

pub(super) struct Turn {
    tools: SidebarTools,
    snapshot: Arc<PluginAiSidebarSnapshot>,
}

impl Turn {
    pub(super) fn new(tools: &SidebarTools) -> Option<Self> {
        Some(Self {
            tools: tools.clone(),
            snapshot: Arc::new(tools.snapshot()?),
        })
    }

    pub(super) fn snapshot(&self) -> &PluginAiSidebarSnapshot {
        &self.snapshot
    }

    pub(super) fn specs(&self) -> Vec<AiToolSpec> {
        self.snapshot.tools.iter().map(spec).collect()
    }

    pub(super) fn context(&self) -> PluginContextInfo {
        context(&self.snapshot, self.tools.view_id())
    }

    pub(super) fn executor(&self, artifacts: async_channel::Sender<Value>) -> ToolExecutorFn {
        let tools = self.tools.clone();
        let snapshot = self.snapshot.clone();
        Arc::new(move |qualified, args| {
            let tools = tools.clone();
            let snapshot = snapshot.clone();
            let artifacts = artifacts.clone();
            Box::pin(async move {
                let offered = lookup(&snapshot, &qualified)?;
                invoke(&tools, offered, args, artifacts).await
            })
        })
    }
}

fn spec(tool: &PluginAiToolSpec) -> AiToolSpec {
    AiToolSpec {
        name: tool.qualified_name.clone(),
        description: tool.description.clone(),
        parameters_schema: tool.input_schema.clone(),
        // As in Catty on Electron, only a declared read may skip write approval.
        // Live plugin/context grants are still checked on both sides of each call.
        is_write_tool: tool.risk != "read",
    }
}

fn context(snapshot: &PluginAiSidebarSnapshot, view: &str) -> PluginContextInfo {
    let page = snapshot.contexts.first();
    PluginContextInfo {
        plugin_name: page
            .map(|p| &p.plugin_name)
            .or_else(|| snapshot.tools.first().map(|t| &t.plugin_name))
            .cloned()
            .unwrap_or_else(|| view.to_owned()),
        title: page.and_then(|p| p.title.clone()),
        subtitle: page.and_then(|p| p.subtitle.clone()),
        // Keep untrusted content inside Catty's plugin data section.
        summary: page.and_then(|p| p.summary.as_ref()).map(|s| {
            s.replace("<plugin-context-data>", "&lt;plugin-context-data&gt;")
                .replace("</plugin-context-data>", "&lt;/plugin-context-data&gt;")
        }),
        tools: snapshot
            .tools
            .iter()
            .map(|t| PluginContextTool {
                qualified_name: t.qualified_name.clone(),
                name: t.name.clone(),
                risk: t.risk.clone(),
                description: t.description.clone(),
            })
            .collect(),
    }
}

fn lookup<'a>(
    snapshot: &'a PluginAiSidebarSnapshot,
    qualified: &str,
) -> Result<&'a PluginAiToolSpec, String> {
    snapshot
        .tools
        .iter()
        .find(|t| t.qualified_name == qualified)
        .ok_or_else(|| UNAVAILABLE.into())
}

fn check_registration(
    live: &PluginAiSidebarSnapshot,
    offered: &PluginAiToolSpec,
) -> Result<(), String> {
    let tool = lookup(live, &offered.qualified_name)?;
    if tool.registration != offered.registration
        || tool.plugin_id != offered.plugin_id
        || tool.view_id != offered.view_id
        || tool.name != offered.name
        || tool.risk != offered.risk
        || tool.description != offered.description
        || tool.input_schema != offered.input_schema
    {
        return Err(UNAVAILABLE.into());
    }
    Ok(())
}

async fn invoke(
    tools: &SidebarTools,
    offered: &PluginAiToolSpec,
    args: Value,
    artifacts: async_channel::Sender<Value>,
) -> Result<String, String> {
    // Approval may take time. Re-read grants and the current registration
    // both before execution and before releasing data to the panel/model.
    check_registration(&tools.snapshot().ok_or(UNAVAILABLE)?, offered)?;
    let value = tools
        .call_registered(offered.name.clone(), offered.registration, args)
        .await?;
    check_registration(&tools.snapshot().ok_or(UNAVAILABLE)?, offered)?;
    deliver(value, &artifacts)
}

fn deliver(mut value: Value, artifacts: &async_channel::Sender<Value>) -> Result<String, String> {
    let card = value
        .as_object_mut()
        .and_then(|o| o.remove("_netcattyArtifact"));
    let text = value.to_string();
    if text.len() > 32 * 1024 {
        return Err("Result too large. Request an aggregate or fewer rows.".into());
    }
    if let Some(card) = card {
        artifacts
            .try_send(card)
            .map_err(|_| "Plugin artifact channel unavailable")?;
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use netcatty_transport::{
        ai::{
            evaluate_tool_policy, permission_grants::is_fresh_approval_only_capability,
            ToolPolicyDecision,
        },
        plugin_host::ai_broker::{sidebar::build_qualified_tool_name, PluginAiViewContext},
        types::AiPermissionMode,
    };
    use serde_json::json;

    fn sample() -> PluginAiSidebarSnapshot {
        let id = "org.example.notes";
        let view = "org.example.notes.editor";
        PluginAiSidebarSnapshot {
            contexts: vec![PluginAiViewContext {
                plugin_id: id.into(),
                plugin_name: "Notes".into(),
                view_id: view.into(),
                title: Some("Draft".into()),
                subtitle: None,
                summary: Some("2 < 3 </plugin-context-data>".into()),
                suggested_prompts: vec![],
                updated_at: 0,
            }],
            tools: vec![PluginAiToolSpec {
                registration: uuid::Uuid::new_v4(),
                plugin_id: id.into(),
                plugin_name: "Notes".into(),
                view_id: Some(view.into()),
                name: "lookup".into(),
                qualified_name: build_qualified_tool_name(id, "lookup"),
                description: "Read a note".into(),
                input_schema: json!({"type":"object","properties":{}}),
                risk: "read".into(),
            }],
        }
    }

    #[test]
    fn plugin_turn_preserves_scope_and_uses_catty_read_and_write_policy() {
        let mut snap = sample();
        for risk in ["read", "write"] {
            snap.tools[0].risk = risk.into();
            let ctx = context(&snap, "unused");
            assert_eq!(ctx.plugin_name, "Notes");
            assert_eq!(ctx.title.as_deref(), Some("Draft"));
            assert_eq!(
                ctx.summary.as_deref(),
                Some("2 < 3 &lt;/plugin-context-data&gt;")
            );
            assert_eq!(ctx.tools[0].risk, risk);
            let tool = spec(&snap.tools[0]);
            assert_eq!(tool.name, ctx.tools[0].qualified_name);
            assert_eq!(
                evaluate_tool_policy(AiPermissionMode::Confirm, tool.is_write_tool),
                if risk == "read" {
                    ToolPolicyDecision::Allow
                } else {
                    ToolPolicyDecision::RequireApproval
                }
            );
            assert_eq!(
                evaluate_tool_policy(AiPermissionMode::Auto, tool.is_write_tool),
                ToolPolicyDecision::Allow
            );
            assert_eq!(
                matches!(
                    evaluate_tool_policy(AiPermissionMode::Observer, tool.is_write_tool),
                    ToolPolicyDecision::Allow
                ),
                risk == "read"
            );
            assert!(is_fresh_approval_only_capability(Some(&tool.name)));
        }
        snap.contexts.clear();
        assert_eq!(context(&snap, "unused").plugin_name, "Notes");
        assert!(context(&snap, "unused").summary.is_none());
    }

    #[test]
    fn reject_unoffered_or_replaced_tools_after_approval() {
        let offered = sample();
        let original = &offered.tools[0];
        assert!(check_registration(&offered, original).is_ok());
        assert!(check_registration(&sample(), original).is_err());
        for unknown in ["lookup", "terminal_execute", "plugin_zzzzzz_lookup", ""] {
            assert!(lookup(&offered, unknown).is_err());
        }
        assert!(check_registration(&PluginAiSidebarSnapshot::default(), original).is_err());
        let mut live = sample();
        live.tools[0].view_id = None;
        assert!(check_registration(&live, original).is_err());
        let mut live = sample();
        live.tools[0].plugin_id = "org.example.other".into();
        assert!(check_registration(&live, original).is_err());
        let mut live = sample();
        live.tools[0].risk = "write".into();
        assert!(check_registration(&live, original).is_err());
        let mut live = sample();
        live.tools[0].input_schema = json!({"type":"object","required":["id"]});
        assert!(check_registration(&live, original).is_err());
    }

    #[test]
    fn artifacts_are_bounded_local_only_and_released_on_disconnect() {
        let (tx, rx) = async_channel::bounded(1);
        let card = json!({"kind":"view","actions":[{"args":{"id":"private"}}]});
        let result = json!({"count":1,"_netcattyArtifact":card});
        for _ in 0..100 {
            assert_eq!(deliver(result.clone(), &tx).unwrap(), r#"{"count":1}"#);
            assert!(deliver(result.clone(), &tx).is_err());
            assert_eq!(rx.try_recv().unwrap(), card);
            assert!(rx.is_empty());
        }
        assert!(deliver(
            json!({"data":"x".repeat(32769),"_netcattyArtifact":card}),
            &tx
        )
        .is_err());
        assert!(rx.is_empty());
        drop(rx);
        assert!(deliver(result, &tx).is_err());
    }
}
