use super::*;

pub(super) fn finding(
    chats: Option<&[Value]>,
    strategy: CloudSyncStrategy,
    local: &Value,
    copies: &[(String, Option<CloudCopy>)],
    records: &Records,
) -> Option<ShrinkFinding> {
    if is_preserve_deletions_strategy(strategy) || strategy == CloudSyncStrategy::PreferCloud {
        return None;
    }
    let chats = chats?;
    // Only the final merge is uploaded. Later providers can replenish or remove
    // chats, so compare it with every cycle baseline, including empty remotes.
    let references =
        std::iter::once((local, false)).chain(copies.iter().filter_map(|(id, copy)| {
            records
                .providers
                .get(id)
                .map(|base| (&base.payload, false))
                .or_else(|| copy.as_ref().map(|remote| (&remote.document, true)))
        }));
    for (reference, via_remote) in references {
        let count = reference
            .get("aiSessions")
            .and_then(Value::as_array)
            .map_or(0, Vec::len);
        if let Some(reason) = netcatty_domain::sync::collection_shrink_reason(count, chats.len()) {
            return Some(ShrinkFinding {
                suspicious: true,
                reason: Some(reason),
                entity_type: Some(netcatty_domain::models::CloudSyncPayloadEntityKey::AiSessions),
                base_count: count,
                outgoing_count: chats.len(),
                lost: count - chats.len(),
                via_remote,
            });
        }
    }
    None
}
