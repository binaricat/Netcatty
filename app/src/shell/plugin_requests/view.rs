use super::*;
use crate::chrome::vault::sidebar::{
    PluginViewBadgeDisplay, PluginViewBadgeTone, VaultNavSidebarPrefs,
};
use crate::runtime::plugin_host_views::{self as views, terminal};

// viewBadgeService.cjs validates even fields that lose to a higher-priority badge.
fn badge_text(value: &Json, limit: usize, ascii: bool) -> Result<Option<String>, &'static str> {
    if value.is_null() {
        return Ok(None);
    }
    let raw = value.as_str().ok_or("Invalid badge text")?;
    let text = raw.trim();
    if raw.chars().any(|ch| ch.is_ascii_control())
        || text.encode_utf16().count() > limit
        || (ascii && !text.is_ascii())
    {
        return Err("Invalid badge text");
    }
    Ok((!text.is_empty()).then(|| text.to_owned()))
}

fn normalize_badge(
    plugin: &str,
    id: &str,
    badge: &Json,
) -> Result<Option<PluginViewBadgeDisplay>, &'static str> {
    if badge.is_null() {
        return Ok(None);
    }
    let fields = badge.as_object().ok_or("Invalid badge")?;
    if fields.keys().any(|k| {
        !matches!(
            k.as_str(),
            "viewId" | "count" | "text" | "dot" | "tone" | "tooltip"
        )
    }) || fields.get("viewId").is_some_and(|v| v != id)
    {
        return Err("Invalid badge fields");
    }
    let count = if badge["count"].is_null() {
        None
    } else {
        let n = badge["count"]
            .as_u64()
            .filter(|n| *n <= 9_007_199_254_740_991)
            .ok_or("Invalid badge count")?;
        (n > 0).then_some(n.min(999) as u32)
    };
    let text = badge_text(&badge["text"], 4, true)?.filter(|_| count.is_none());
    let dot = match fields.get("dot") {
        None => false,
        Some(v) => v.as_bool().ok_or("Invalid badge dot")? && text.is_none() && count.is_none(),
    };
    let tooltip = badge_text(&badge["tooltip"], 160, false)?;
    let tone = match fields
        .get("tone")
        .map(|v| v.as_str().unwrap_or(""))
        .unwrap_or("default")
    {
        "default" => PluginViewBadgeTone::Default,
        "info" => PluginViewBadgeTone::Info,
        "warning" => PluginViewBadgeTone::Warning,
        "danger" => PluginViewBadgeTone::Danger,
        _ => return Err("Invalid badge tone"),
    };
    Ok(
        (count.is_some() || text.is_some() || dot).then(|| PluginViewBadgeDisplay {
            plugin_id: plugin.into(),
            view_id: id.into(),
            count,
            text,
            dot,
            tone,
            tooltip,
        }),
    )
}

impl NetcattyShell {
    pub(super) fn plugin_view_action(
        &mut self,
        request: PluginRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let args = &request.args;
        let id = args[0]
            .as_str()
            .or_else(|| args[0]["viewId"].as_str())
            .unwrap_or_default();
        if !id
            .strip_prefix(request.plugin_id.as_str())
            .is_some_and(|suffix| suffix.starts_with('.'))
            || id.len() > 256
        {
            request.respond(Err("Invalid plugin view ID"));
            return;
        }
        let value = if request.method == "views.setBadge" {
            let badge = if args[0].is_string() {
                &args[1]
            } else {
                &args[0]
            };
            match normalize_badge(&request.plugin_id, id, badge) {
                Ok(badge) => badge,
                Err(error) => {
                    request.respond(Err(error));
                    return;
                }
            }
        } else {
            if !args[0]
                .as_object()
                .is_some_and(|o| o.keys().all(|k| matches!(k.as_str(), "viewId" | "params")))
                || args[0]["params"].to_string().len()
                    > crate::chrome::plugins::PLUGIN_UI_MAX_ACTIVATE_PARAMS_BYTES
            {
                request.respond(Err("Invalid view parameters"));
                return;
            }
            None
        };
        if views::overlay::contributions(cx)
            .iter()
            .any(|v| v.view_id == id && v.plugin_id == request.plugin_id)
        {
            if request.method != "views.open" {
                request.respond(Err("Unsupported badge location"));
                return;
            }
            let params = args[0].get("params").cloned();
            let plugin = request.plugin_id.clone();
            let id = id.to_owned();
            self.show_plugin_placement(&plugin, &id, params, Some(request), window, cx);
            return;
        }
        if terminal::catalog(cx).is_some_and(|catalog| {
            catalog.views.iter().any(|v| {
                v.plugin_id == request.plugin_id
                    && v.plugin_version == request.version
                    && v.view_id == id
            })
        }) {
            if request.method == "views.open" {
                let params = args[0].get("params").cloned();
                match self.open_terminal_plugin(id, None, json!({}), window, cx) {
                    Ok(key) => {
                        views::activate(&key, "terminal-sidebar".into(), params, request, cx)
                    }
                    Err(error) => request.respond(Err(error)),
                }
            } else {
                terminal::update_badge(id, value, cx);
                request.respond(Ok(None));
            }
            return;
        }
        if !cx.has_global::<VaultNavSidebarPrefs>() {
            return;
        }
        let prefs = cx.global_mut::<VaultNavSidebarPrefs>();
        let Some(index) = prefs
            .plugin_pages
            .iter()
            .position(|p| p.plugin_id == request.plugin_id && p.plugin_view_id == id)
        else {
            request.respond(Err("View unavailable"));
            return;
        };
        if request.method == "views.open" {
            let nav = prefs.plugin_pages[index].nav_id.clone();
            if !prefs.visible_ids().contains(&nav) {
                request.respond(Err("View hidden"));
                return;
            }
            prefs.selected_plugin_nav_id = Some(nav);
            self.select_tab(VAULT_TAB_ID.into(), window, cx);
            views::ensure_view(&request.plugin_id, id, cx);
            let key = id.to_owned();
            let params = args[0].get("params").cloned();
            views::activate(&key, "vault-page".into(), params, request, cx);
        } else {
            let page = &mut prefs.plugin_pages[index];
            if page.badge != value {
                page.badge = value;
                cx.refresh_windows();
            }
            request.respond(Ok(None));
        }
    }
}

#[::core::prelude::v1::test]
fn badge_precedence_clearing_and_validation() {
    let parse = |value: Json| normalize_badge("com.example", "com.example.tool", &value);
    let count = parse(json!({"count":1200,"dot":true,"text":"test","tooltip":"  维护  "}))
        .unwrap()
        .unwrap();
    assert_eq!(
        (count.count, count.text, count.dot, count.tooltip.as_deref()),
        (Some(999), None, false, Some("维护"))
    );
    assert_eq!(
        parse(json!({"text":" test ","count":0,"dot":true}))
            .unwrap()
            .unwrap()
            .text
            .as_deref(),
        Some("test")
    );
    for value in [
        Json::Null,
        json!({"count":0}),
        json!({"text":" "}),
        json!({"dot":false}),
    ] {
        assert_eq!(parse(value), Ok(None));
    }
    for value in [
        json!({"count":-1}),
        json!({"count":1.2}),
        json!({"tone":"custom"}),
        json!({"dot":"yes"}),
        json!({"tooltip":"😀".repeat(81)}),
        json!({"count":1,"text":"abcde"}),
        json!({"text":"中文"}),
        json!({"text":"a\nb"}),
        json!({"unknown":true}),
        json!({"viewId":"other.tool"}),
    ] {
        assert!(parse(value).is_err());
    }
}
