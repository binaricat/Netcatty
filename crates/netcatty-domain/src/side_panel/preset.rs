//! The versioned, device-local Electron workspace layout preset.
use super::*;
use std::collections::HashSet;

pub const PRESET_KEY: &str = "netcatty_workspace_layout_preset_v1";

#[derive(Deserialize)]
struct Preset {
    version: u8,
    layout: SidePanelLayout,
}

fn valid(layout: &SidePanelLayout) -> bool {
    fn check<'a>(
        node: &'a SidePanelNode,
        ids: &mut HashSet<&'a str>,
        tools: &mut HashSet<&'a SidePanelTool>,
    ) -> bool {
        match node {
            SidePanelNode::Pane { id, tool } => {
                !id.is_empty()
                    && ids.insert(id)
                    && tools.insert(tool)
                    && tools.len() <= MAX_SIDE_PANEL_PANES
                    && match tool {
                        SidePanelTool::Builtin(_) => true,
                        SidePanelTool::PluginView(key) => SidePanelTool::is_valid_plugin_tool(key),
                    }
            }
            SidePanelNode::Split {
                id,
                children,
                sizes,
                ..
            } => {
                !id.is_empty()
                    && ids.insert(id)
                    && children.len() >= 2
                    && children.len() == sizes.len()
                    && sizes.iter().all(|size| size.is_finite() && *size > 0.0)
                    && sizes.iter().sum::<f32>().is_finite()
                    && children.iter().all(|child| check(child, ids, tools))
            }
        }
    }
    check(&layout.root, &mut HashSet::new(), &mut HashSet::new())
        && collect_side_panel_panes(&layout.root)
            .iter()
            .any(|(id, _)| *id == layout.focused_pane_id)
}

pub fn decode(raw: &str) -> Option<SidePanelLayout> {
    let preset: Preset = serde_json::from_str(raw).ok()?;
    (preset.version == 1 && valid(&preset.layout)).then_some(preset.layout)
}

pub fn encode(layout: &SidePanelLayout) -> Option<String> {
    valid(layout).then(|| {
        serde_json::json!({
            "version": 1, "layout": {"root": layout.root, "focusedPaneId": layout.focused_pane_id}
        })
        .to_string()
    })
}

pub fn resolve(
    layout: &SidePanelLayout,
    allow_sftp: bool,
    allow_browser: bool,
    mut next_id: impl FnMut() -> String,
) -> Option<SidePanelLayout> {
    use BuiltinSidePanelTool::{Browser, Sftp};
    let mut fresh = layout.clone();
    for (id, tool) in collect_side_panel_panes(&layout.root) {
        if matches!(tool, SidePanelTool::Builtin(Sftp)) && !allow_sftp
            || matches!(tool, SidePanelTool::Builtin(Browser)) && !allow_browser
        {
            fresh = close_side_panel_pane(&fresh, id)?;
        }
    }
    fn rekey(node: &mut SidePanelNode, focus: &mut String, next: &mut impl FnMut() -> String) {
        match node {
            SidePanelNode::Pane { id, .. } => {
                let new = next();
                if id == focus {
                    focus.clone_from(&new);
                }
                *id = new;
            }
            SidePanelNode::Split { id, children, .. } => {
                *id = next();
                for child in children {
                    rekey(child, focus, next);
                }
            }
        }
    }
    rekey(&mut fresh.root, &mut fresh.focused_pane_id, &mut next_id);
    Some(fresh)
}

#[cfg(test)]
mod tests {
    use super::*;
    const RAW: &str = r#"{"version":1,"layout":{"focusedPaneId":"a","root":{"id":"split","type":"split","direction":"horizontal","sizes":[0.3,0.7],"children":[{"id":"a","type":"pane","tool":"sftp"},{"id":"b","type":"pane","tool":"notes"}]}}}"#;

    #[test]
    fn preset_roundtrip_rekeys_and_prunes() {
        let layout = decode(RAW).unwrap();
        assert_eq!(decode(&encode(&layout).unwrap()), Some(layout.clone()));
        let mut i = 0;
        let mut next = || {
            i += 1;
            format!("fresh-{i}")
        };
        let full = resolve(&layout, true, true, &mut next).unwrap();
        assert_eq!(full.focused_pane_id, "fresh-2");
        let filtered = resolve(&layout, false, false, &mut next).unwrap();
        assert_eq!(filtered.focused_pane_id, "fresh-4");
        assert!(matches!(
            filtered.root,
            SidePanelNode::Pane {
                tool: SidePanelTool::Builtin(BuiltinSidePanelTool::Notes),
                ..
            }
        ));
        assert!(
            resolve(
                &decode(&RAW.replace("notes", "browser")).unwrap(),
                false,
                false,
                next
            )
            .is_none()
        );
    }

    #[test]
    fn invalid_preset_is_ignored() {
        for invalid in [
            RAW.replace(":1,", ":2,"),
            RAW.replace("notes", "sftp"),
            RAW.replace("notes", "unknown"),
            RAW.replace("0.3", "0"),
            RAW.replace("0.3,", ""),
            RAW.replace("\"b\"", "\"a\""),
            RAW.replacen("\"a\"", "\"split\"", 1),
        ] {
            assert!(decode(&invalid).is_none(), "{invalid}");
        }
    }
}
