use super::{HashSet, MAX_AGENT_TARGETS};

/// Match the URL policy in domain/pluginConnection.ts. A text prefix
/// cannot distinguish a loopback host from a longer domain or userinfo.
pub fn is_safe_plugin_authentication_url(raw: &str) -> bool {
    let Ok(url) = url::Url::parse(raw.trim()) else {
        return false;
    };
    if !url.username().is_empty() || url.password().is_some() || !url.has_host() {
        return false;
    }
    if url.scheme() == "https" {
        return true;
    }
    if url.scheme() != "http" {
        return false;
    }
    match url.host() {
        Some(url::Host::Domain("localhost")) => true,
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginHostDraftFields {
    pub label: String,
    pub hostname: String,
    pub username: String,
    pub port: u16,
    pub group: String,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginHostFieldChange {
    pub field: &'static str,
    pub before: String,
    pub after: String,
}

/// Compute exact field-by-field diff (`pluginHostFieldDiff` in `domain/pluginHostActions.ts`).
pub fn plugin_host_field_diff(
    before: Option<&PluginHostDraftFields>,
    after: &PluginHostDraftFields,
) -> Vec<PluginHostFieldChange> {
    let mut diffs = Vec::new();
    let cmp = |field: &'static str, b: String, a: String, out: &mut Vec<PluginHostFieldChange>| {
        if b != a {
            out.push(PluginHostFieldChange {
                field,
                before: b,
                after: a,
            });
        }
    };
    cmp(
        "label",
        before.map(|x| x.label.clone()).unwrap_or_default(),
        after.label.clone(),
        &mut diffs,
    );
    cmp(
        "hostname",
        before.map(|x| x.hostname.clone()).unwrap_or_default(),
        after.hostname.clone(),
        &mut diffs,
    );
    cmp(
        "username",
        before.map(|x| x.username.clone()).unwrap_or_default(),
        after.username.clone(),
        &mut diffs,
    );
    cmp(
        "port",
        before.map(|x| x.port.to_string()).unwrap_or_default(),
        after.port.to_string(),
        &mut diffs,
    );
    cmp(
        "group",
        before.map(|x| x.group.clone()).unwrap_or_default(),
        after.group.clone(),
        &mut diffs,
    );
    cmp(
        "tags",
        before.map(|x| x.tags.join(", ")).unwrap_or_default(),
        after.tags.join(", "),
        &mut diffs,
    );
    diffs
}

/// Guard blocking plugin host drafts from modifying managed SSH-config sources.
pub fn plugin_host_draft_touches_managed_source(
    draft_group: &str,
    managed_source_groups: &[String],
) -> bool {
    let g = draft_group.trim();
    !g.is_empty()
        && managed_source_groups
            .iter()
            .any(|mg| g == mg || g.starts_with(&format!("{mg}/")))
}

/// Validate `PluginAgentHost` selected terminal targets (max 32 unique, all must remain connected).
pub fn validate_plugin_agent_targets(
    selected_ids: &[String],
    connected_session_ids: &HashSet<String>,
) -> Result<Vec<String>, &'static str> {
    let mut unique = Vec::new();
    let mut seen = HashSet::new();
    for id in selected_ids {
        if !connected_session_ids.contains(id) {
            return Err("Selected terminal session is no longer connected");
        }
        if seen.insert(id.clone()) {
            unique.push(id.clone());
        }
        if unique.len() > MAX_AGENT_TARGETS {
            return Err("Exceeded maximum 32 agent targets");
        }
    }
    if unique.is_empty() {
        return Err("At least one connected terminal target is required");
    }
    Ok(unique)
}
