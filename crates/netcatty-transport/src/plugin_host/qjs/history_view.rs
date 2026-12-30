//! Pure, offline SDK conversion. No plugin code, host bridge, module loader,
//! execution grants or JS objects cross this boundary.
use super::super::ai_broker::{sidebar::build_qualified_tool_name, PluginAiSidebarSnapshot};
use rquickjs::{Context, Function, Runtime};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

const LIMIT: usize = 256 * 1024;

/// Old Electron results carry an origin stamp. It identifies the source for
/// presentation only. Offer action *descriptions* only when the original tool
/// is registered in this same view now. Callers must still prompt on click.
pub fn historical_tool_view(
    artifact: &Value,
    qualified: &str,
    view: &str,
    snapshot: &PluginAiSidebarSnapshot,
    dark: bool,
) -> Option<Value> {
    let plugin = artifact["_netcattyPluginId"].as_str()?;
    let source = artifact["_netcattyToolName"].as_str()?;
    if !(1..=160).contains(&plugin.len())
        || !(1..=64).contains(&source.len())
        || !view.strip_prefix(plugin)?.starts_with('.')
        || build_qualified_tool_name(plugin, source) != qualified
        || artifact["kind"] == "view"
    {
        return None;
    }
    let stamped = artifact.get("_netcattyViewId");
    if stamped.is_some_and(|v| v.as_str() != Some(view)) {
        return None;
    }
    let raw = serde_json::to_vec(artifact).ok()?;
    if raw.len() > LIMIT {
        return None;
    }
    let scoped = snapshot
        .tools
        .iter()
        .filter(|t| t.plugin_id == plugin && t.view_id.as_deref().is_none_or(|v| v == view));
    // A global tool registered without a view also lacks a view stamp in
    // Electron. Never promote its actions to a different, view-local tool.
    let allow_actions = scoped.clone().any(|t| {
        t.qualified_name == qualified
            && t.name == source
            && t.view_id.as_deref() == stamped.and_then(Value::as_str)
    });
    let tools: Vec<_> = scoped
        .filter(|t| allow_actions && (stamped.is_some() || t.view_id.is_none()))
        .map(|t| json!({"name": t.name, "inputSchema": t.input_schema, "viewId": t.view_id}))
        .collect();
    let tools = serde_json::to_vec(&tools).ok()?;
    if tools.len() > 2 * LIMIT {
        return None;
    }
    let rt = Runtime::new().ok()?;
    rt.set_memory_limit(12 << 20);
    rt.set_max_stack_size(512 << 10);
    let deadline = Instant::now() + Duration::from_millis(150);
    rt.set_interrupt_handler(Some(Box::new(move || Instant::now() > deadline)));
    let ctx = Context::full(&rt).ok()?;
    let result = ctx
        .with(|ctx| -> rquickjs::Result<String> {
            ctx.eval::<(), _>(include_str!("history_view.js"))?;
            let convert: Function = ctx.globals().get("convert")?;
            let theme = if dark { "dark" } else { "light" };
            convert.call((ctx.json_parse(raw)?, theme, ctx.json_parse(tools)?, view))
        })
        .ok()?;
    if result.len() > LIMIT || Instant::now() > deadline {
        return None;
    }
    serde_json::from_str(&result).ok()
}

#[cfg(test)]
mod tests {
    use super::super::super::ai_broker::PluginAiToolSpec;
    use super::*;

    const PLUGIN: &str = "io.example.weather";
    const VIEW: &str = "io.example.weather.forecast";

    fn tool(name: &str) -> PluginAiToolSpec {
        PluginAiToolSpec {
            registration: uuid::Uuid::new_v4(),
            plugin_id: PLUGIN.into(),
            plugin_name: "Weather".into(),
            name: name.into(),
            qualified_name: build_qualified_tool_name(PLUGIN, name),
            description: String::new(),
            input_schema: json!({"type":"object","properties":{"city":{"type":"string"}},"required":["city"]}),
            risk: "write".into(),
            view_id: Some(VIEW.into()),
        }
    }

    fn sample() -> (PluginAiSidebarSnapshot, Value) {
        let snap = PluginAiSidebarSnapshot {
            tools: vec![tool("forecast"), tool("save")],
            ..Default::default()
        };
        let data = json!({
            "_netcattyPluginId":PLUGIN,"_netcattyViewId":VIEW,"_netcattyToolName":"forecast",
            "kind":"sql-result","title":"Weather","sql":"select city","columns":["City"],"rows":[["Paris"]],
            "openAction":{"label":"Save","toolName":"save","args":{"city":"Paris"}}
        });
        (snap, data)
    }

    #[test]
    fn sdk_restores_table_cells_and_drawing_commands() {
        let (snap, mut data) = sample();
        let name = &snap.tools[0].qualified_name;
        let table = historical_tool_view(&data, name, VIEW, &snap, false).unwrap();
        assert!(table["content"].to_string().contains("Paris"));
        assert_eq!(table["actions"][0]["toolName"], "save");
        data["kind"] = json!("bi-chart");
        data["chartSpec"] = json!({"type":"bar","categories":["day"],"series":[{"id":"a","name":"rain","values":[2]}]});
        for _ in 0..12 {
            let chart = historical_tool_view(&data, name, VIEW, &snap, true).unwrap();
            assert!(chart["content"].to_string().contains("drawing"));
        }
    }

    #[test]
    fn stale_stamps_and_changed_tools_cannot_request_actions() {
        let (mut snap, mut data) = sample();
        let name = snap.tools[0].qualified_name.clone();
        assert!(
            historical_tool_view(&data, "plugin_000000_forecast", VIEW, &snap, false).is_none()
        );
        assert!(
            historical_tool_view(&data, &name, "io.example.weather.other", &snap, false).is_none()
        );
        data["openAction"]["args"]["city"] = json!(7);
        assert_eq!(
            historical_tool_view(&data, &name, VIEW, &snap, false).unwrap()["actions"],
            json!([])
        );
        data["openAction"]["args"]["city"] = json!("Paris");
        snap.tools.remove(0);
        assert_eq!(
            historical_tool_view(&data, &name, VIEW, &snap, false).unwrap()["actions"],
            json!([])
        );
        data["title"] = json!("x".repeat(LIMIT));
        assert!(historical_tool_view(&data, &name, VIEW, &snap, false).is_none());
    }
}
