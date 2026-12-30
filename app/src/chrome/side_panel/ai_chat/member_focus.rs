use super::*;
use serde_json::Value;

/// The workspace panel holds a full chat snapshot, including terminal chats
/// from before the split. Don't open a panel or read the vault on the UI thread.
pub(crate) fn recent_workspace_member(
    state: &AiChatPanelState,
    tab: &str,
    members: &[String],
    persisted: &[Value],
    cx: &App,
) -> Option<String> {
    let live = cx.try_global::<AiPanelRuntimeGlobal>().and_then(|global| {
        let mut key = bridge_api::panel_key(state);
        key.2 = tab.to_owned();
        let panel = global.by_terminal.get(&key)?.try_lock()?;
        Some(panel.sessions.clone())
    });
    rank_members(
        members,
        live.as_deref().map(Vec::as_slice).unwrap_or_default(),
        persisted,
    )
}

fn rank_members(
    members: &[String],
    live: &[LiveChatSession],
    persisted: &[Value],
) -> Option<String> {
    let mut activity: HashMap<&str, f64> = members.iter().map(|id| (id.as_str(), 0.)).collect();
    let mut record = |scope: &Value, time: f64| {
        if scope["type"] != "terminal" {
            return;
        }
        if let Some(id) = scope["targetId"].as_str().filter(|id| !id.is_empty()) {
            if let Some(last) = activity.get_mut(id) {
                *last = last.max(time);
            }
        }
    };
    if live.is_empty() {
        for row in persisted {
            record(&row["scope"], row["updatedAt"].as_f64().unwrap_or_default());
        }
    } else {
        for chat in live {
            if let Some(row) = chat.source.as_deref() {
                let stamp = row["updatedAt"].as_f64().unwrap_or_default();
                record(&row["scope"], stamp.max(chat.updated_at as f64));
            }
        }
    }
    // Strict comparison preserves tree order on ties, independent of sidebar order.
    let mut best = None;
    let mut latest = 0.;
    for id in members {
        let time = activity[id.as_str()];
        if time > latest {
            best = Some(id.clone());
            latest = time;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[::core::prelude::v1::test]
    fn workspace_member_recency_prefers_live_snapshot_then_tree_order_on_ties() {
        let ids = ["a".to_owned(), "b".to_owned()];
        let row = |id: &str, time: f64| {
            json!({
                "id":id, "scope":{"type":"terminal","targetId":id}, "updatedAt":time
            })
        };
        let disk = [row("a", 99.)];
        let mut live =
            [row("b", 5.8), row("a", 5.1)].map(|r| LiveChatSession::from_record(r).unwrap());
        assert_eq!(rank_members(&ids, &live, &disk).as_deref(), Some("b"));
        live[1].updated_at = 6;
        assert_eq!(rank_members(&ids, &live, &disk).as_deref(), Some("a"));
        assert_eq!(
            rank_members(&ids, &[], &[row("b", 4.), row("a", 4.)]).as_deref(),
            Some("a")
        );
        assert_eq!(
            rank_members(&ids, &[], &[row("b", 0.), row("a", -1.)]),
            None
        );
    }
}
