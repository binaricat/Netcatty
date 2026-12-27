use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostPickerTrigger {
    pub query: String,
    pub start_offset: usize,
    pub trigger: char,
}

pub fn get_host_picker_trigger_range(text_before_cursor: &str) -> Option<HostPickerTrigger> {
    let bytes = text_before_cursor.as_bytes();
    let mut i = bytes.len();
    while i > 0 {
        let prev = text_before_cursor[..i].chars().next_back()?;
        let prev_start = i - prev.len_utf8();
        if prev == '@' || prev == '/' {
            let preceded_by_boundary = prev_start == 0
                || text_before_cursor[..prev_start]
                    .chars()
                    .next_back()
                    .is_some_and(char::is_whitespace);
            if preceded_by_boundary {
                return Some(HostPickerTrigger {
                    query: text_before_cursor[i..].to_string(),
                    start_offset: prev_start,
                    trigger: prev,
                });
            }
            return None;
        }
        if prev.is_whitespace() {
            return None;
        }
        i = prev_start;
    }
    None
}

pub fn is_ssh_candidate_host(host: &NoteHostCandidate) -> bool {
    !host.hostname.trim().is_empty()
        && (host.protocol.trim().is_empty() || host.protocol.eq_ignore_ascii_case("ssh"))
}

pub fn get_host_link_label(host: &NoteHostCandidate) -> String {
    let trimmed = host.label.trim();
    if !trimmed.is_empty() {
        return trimmed.to_string();
    }
    let user = host.username.trim();
    if !user.is_empty() {
        format!("{user}@{}", host.hostname.trim())
    } else {
        host.hostname.trim().to_string()
    }
}

pub(super) fn encode_ssh_userinfo_component(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => {
                out.push('%');
                out.push_str(&format!("{byte:02X}"));
            }
        }
    }
    out
}

pub fn format_ssh_deep_link_for_host(host: &NoteHostCandidate) -> String {
    let raw_host = host.hostname.trim();
    let host_part = if raw_host.contains(':') && !raw_host.starts_with('[') {
        format!("[{raw_host}]")
    } else {
        raw_host.to_string()
    };
    let user = host.username.trim();
    let user_part = if user.is_empty() {
        String::new()
    } else {
        format!("{}@", encode_ssh_userinfo_component(user))
    };
    let port_part = if host.port != 0 && host.port != 22 {
        format!(":{}", host.port)
    } else {
        String::new()
    };
    format!("ssh://{user_part}{host_part}{port_part}")
}

pub fn filter_host_picker_hosts(
    hosts: &[NoteHostCandidate],
    query: &str,
) -> Vec<NoteHostCandidate> {
    let normalized = query.trim().to_lowercase();
    hosts
        .iter()
        .filter(|host| is_ssh_candidate_host(host))
        .filter(|host| {
            normalized.is_empty()
                || [&host.label, &host.hostname, &host.username]
                    .into_iter()
                    .chain(&host.tags)
                    .map(String::as_str)
                    .filter(|part| !part.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ")
                    .to_lowercase()
                    .contains(&normalized)
        })
        .take(8)
        .cloned()
        .collect()
}

pub(super) fn handle_host_picker_key(
    owner: WindowId,
    body_key: &str,
    editor: &Entity<BlockEditorState>,
    key: &str,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let Some(state) = WindowState::<NotesUiTransientState>::get_existing_mut(owner, cx) else {
        return false;
    };
    let Some(picker) = state.host_picker.as_mut().filter(|p| p.open && p.body_key == body_key) else {
        return false;
    };
    let candidates = filter_host_picker_hosts(&state.active_hosts, &picker.query);
    if !should_handle_host_picker_navigation_key(picker.open, key, candidates.len()) {
        return false;
    }
    if key.eq_ignore_ascii_case("escape") {
        state.host_picker = None;
        window.refresh();
        return true;
    }
    let len = candidates.len();
    let current = picker.selected_index.min(len - 1);
    picker.selected_index = match key.to_ascii_lowercase().as_str() {
        "up" | "arrowup" => (current + len - 1) % len,
        "down" | "arrowdown" => (current + 1) % len,
        _ => {
            return accept_host_picker_selection_cb(
                owner, body_key, &candidates[current], editor, window, cx,
            );
        }
    };
    picker.scroll.scroll_to_item(picker.selected_index);
    window.refresh();
    true
}

pub fn should_handle_host_picker_navigation_key(
    picker_open: bool,
    key: &str,
    available_host_count: usize,
) -> bool {
    if !picker_open {
        return false;
    }
    if key.eq_ignore_ascii_case("escape") {
        return true;
    }
    if available_host_count == 0 {
        return false;
    }
    matches!(
        key.to_ascii_lowercase().as_str(),
        "down" | "arrowdown" | "up" | "arrowup" | "enter" | "return" | "tab"
    )
}

#[derive(Debug, Clone, Copy)]
pub struct HostPickerPopupGeometry {
    pub left: f32,
    pub top: f32,
}

pub(super) const HOST_PICKER_WIDTH: f32 = 384.0;
pub(super) const HOST_PICKER_EDGE_PADDING: f32 = 8.0;
pub(super) const HOST_PICKER_TOP_FLOOR: f32 = 32.0;
pub(super) const HOST_PICKER_VERTICAL_GAP: f32 = 10.0;
pub(super) const HOST_PICKER_HEADER_HEIGHT: f32 = 37.0;
pub(super) const HOST_PICKER_ROW_HEIGHT: f32 = 34.0;
pub(super) const HOST_PICKER_EMPTY_HEIGHT: f32 = 40.0;
pub(super) const HOST_PICKER_LIST_VERTICAL_PADDING: f32 = 8.0;
pub(super) const HOST_PICKER_LIST_MAX_HEIGHT: f32 = 256.0;
pub(super) const LINK_ACTION_SIZE: f32 = 28.0;
pub(super) const LINK_ACTION_HOVER_PADDING: f32 = 10.0;

pub fn get_estimated_host_picker_height(available_host_count: usize) -> f32 {
    let list_height = if available_host_count > 0 {
        available_host_count as f32 * HOST_PICKER_ROW_HEIGHT + HOST_PICKER_LIST_VERTICAL_PADDING
    } else {
        HOST_PICKER_EMPTY_HEIGHT
    };
    HOST_PICKER_HEADER_HEIGHT + HOST_PICKER_LIST_MAX_HEIGHT.min(list_height)
}

pub fn resolve_host_picker_popup_position(
    anchor_rect: Bounds<Pixels>,
    container_rect: Bounds<Pixels>,
    available_host_count: usize,
    viewport_height: f32,
) -> HostPickerPopupGeometry {
    let estimated_height = get_estimated_host_picker_height(available_host_count);
    let container_w = f32::from(container_rect.size.width);
    let container_h = f32::from(container_rect.size.height);
    let container_top = f32::from(container_rect.origin.y);
    let container_left = f32::from(container_rect.origin.x);
    let anchor_top = f32::from(anchor_rect.origin.y);
    let anchor_bottom = f32::from(anchor_rect.bottom());
    let anchor_left = f32::from(anchor_rect.origin.x);

    let max_left = (container_w - HOST_PICKER_WIDTH - HOST_PICKER_EDGE_PADDING)
        .max(HOST_PICKER_EDGE_PADDING);
    let left = (anchor_left - container_left)
        .min(max_left)
        .max(HOST_PICKER_EDGE_PADDING);

    let visible_bottom = (container_top + container_h).min(viewport_height);
    let visible_top = container_top.max(0.0);
    let space_below = visible_bottom - anchor_bottom - HOST_PICKER_VERTICAL_GAP;
    let space_above = anchor_top - visible_top - HOST_PICKER_VERTICAL_GAP;
    let should_open_above = space_below < estimated_height && space_above > space_below;
    let below_top = anchor_bottom - container_top + HOST_PICKER_VERTICAL_GAP;
    let above_top = anchor_top - container_top - estimated_height - HOST_PICKER_VERTICAL_GAP;
    let max_top = (container_h - estimated_height - HOST_PICKER_EDGE_PADDING)
        .max(HOST_PICKER_TOP_FLOOR);
    let top = if should_open_above {
        above_top.max(HOST_PICKER_TOP_FLOOR)
    } else {
        below_top.min(max_top).max(HOST_PICKER_TOP_FLOOR)
    };
    HostPickerPopupGeometry { left, top }
}

pub fn is_pointer_inside_link_action_hover_zone(
    left: f32,
    top: f32,
    x: f32,
    y: f32,
) -> bool {
    x >= left - LINK_ACTION_HOVER_PADDING
        && x <= left + LINK_ACTION_SIZE + LINK_ACTION_HOVER_PADDING
        && y >= top - LINK_ACTION_HOVER_PADDING
        && y <= top + LINK_ACTION_SIZE + LINK_ACTION_HOVER_PADDING
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshDeepLinkTarget {
    pub raw_url: String,
    pub username: Option<String>,
    pub password: Option<String>,
    pub hostname: String,
    pub port: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoteHostLinkOpenTarget {
    SavedHost { host_id: String, label: String },
    DraftSsh {
        label: String,
        hostname: String,
        username: String,
        port: u16,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoteLinkTarget {
    Host(NoteHostLinkOpenTarget),
    ExternalUrl(String),
}

pub(super) fn normalize_deep_link_hostname(value: &str) -> String {
    let trimmed = value.trim();
    let unwrapped = trimmed
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(trimmed);
    unwrapped.to_ascii_lowercase()
}

pub(super) fn decode_percent_component(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (
                (bytes[i + 1] as char).to_digit(16),
                (bytes[i + 2] as char).to_digit(16),
            ) {
                out.push(((hi << 4) | lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| value.to_string())
}

pub(super) fn has_url_scheme(value: &str) -> bool {
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_alphabetic() {
        return false;
    }
    for ch in chars {
        if ch == ':' {
            return true;
        }
        if !(ch.is_ascii_alphanumeric() || matches!(ch, '+' | '.' | '-')) {
            return false;
        }
    }
    false
}

pub fn parse_ssh_deep_link(raw_url: &str) -> Option<SshDeepLinkTarget> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parsed = url::Url::parse(trimmed).ok()?;
    if !parsed.scheme().eq_ignore_ascii_case("ssh") {
        return None;
    }
    let hostname = parsed.host_str().map(normalize_deep_link_hostname)?;
    if hostname.is_empty() {
        return None;
    }
    let port = parsed.port();
    if port == Some(0) {
        return None;
    }
    let username = if parsed.username().is_empty() {
        None
    } else {
        let decoded = decode_percent_component(parsed.username()).trim().to_string();
        (!decoded.is_empty()).then_some(decoded)
    };
    let password = parsed.password().map(decode_percent_component);
    Some(SshDeepLinkTarget {
        raw_url: trimmed.to_string(),
        username,
        password,
        hostname,
        port,
    })
}

pub fn find_ssh_deep_link_host<'a>(
    hosts: &'a [NoteHostCandidate],
    target: &SshDeepLinkTarget,
) -> Option<&'a NoteHostCandidate> {
    let target_host = normalize_deep_link_hostname(&target.hostname);
    let target_port = target.port.unwrap_or(22);
    let matches: Vec<&NoteHostCandidate> = hosts
        .iter()
        .filter(|host| {
            if !is_ssh_candidate_host(host) {
                return false;
            }
            if normalize_deep_link_hostname(&host.hostname) != target_host {
                return false;
            }
            if let Some(ref req_user) = target.username {
                if host.username.trim() != req_user {
                    return false;
                }
            }
            let host_port = if host.port == 0 { 22 } else { host.port };
            host_port == target_port
        })
        .collect();
    if matches.len() == 1 {
        Some(matches[0])
    } else {
        None
    }
}

pub(super) fn is_document_relative_link(value: &str) -> bool {
    let trimmed = value.trim();
    trimmed.starts_with('#')
        || trimmed.starts_with('/')
        || trimmed.starts_with("./")
        || trimmed.starts_with("../")
        || trimmed.contains('/')
        || trimmed.contains('?')
        || trimmed.contains('#')
}

pub(super) fn parse_bare_host_reference(value: &str) -> Option<SshDeepLinkTarget> {
    let decoded = decode_percent_component(value);
    let trimmed = decoded
        .trim()
        .trim_start_matches("./")
        .trim_end_matches('/');
    if trimmed.is_empty()
        || trimmed.contains(' ')
        || trimmed.starts_with('#')
        || trimmed.starts_with('/')
        || has_url_scheme(trimmed)
    {
        return None;
    }
    parse_ssh_deep_link(&format!("ssh://{trimmed}"))
}

pub(super) fn find_host_by_label<'a>(
    hosts: &'a [NoteHostCandidate],
    label: &str,
) -> Option<&'a NoteHostCandidate> {
    let needle = label.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return None;
    }
    let matches: Vec<&NoteHostCandidate> = hosts
        .iter()
        .filter(|host| is_ssh_candidate_host(host) && host.label.trim().to_ascii_lowercase() == needle)
        .collect();
    if matches.len() == 1 {
        Some(matches[0])
    } else {
        None
    }
}

pub fn build_ssh_note_link_open_host(
    hosts: &[NoteHostCandidate],
    href: &str,
    label: Option<&str>,
) -> Option<NoteHostLinkOpenTarget> {
    let normalized_href = href.trim();
    if let Some(target) = parse_ssh_deep_link(normalized_href) {
        if let Some(matched) = find_ssh_deep_link_host(hosts, &target) {
            return Some(NoteHostLinkOpenTarget::SavedHost {
                host_id: matched.id.clone(),
                label: get_host_link_label(matched),
            });
        }
        let username = target.username.unwrap_or_default();
        let display = if username.is_empty() {
            target.hostname.clone()
        } else {
            format!("{username}@{}", target.hostname)
        };
        return Some(NoteHostLinkOpenTarget::DraftSsh {
            label: display,
            hostname: target.hostname,
            username,
            port: target.port.unwrap_or(22),
        });
    }

    if has_url_scheme(normalized_href) || is_document_relative_link(normalized_href) {
        return None;
    }

    let mut references = Vec::new();
    if !normalized_href.is_empty() {
        references.push(normalized_href);
    }
    if let Some(lbl) = label.map(str::trim).filter(|s| !s.is_empty()) {
        references.push(lbl);
    }

    for reference in &references {
        if let Some(target) = parse_bare_host_reference(reference) {
            if let Some(matched) = find_ssh_deep_link_host(hosts, &target) {
                return Some(NoteHostLinkOpenTarget::SavedHost {
                    host_id: matched.id.clone(),
                    label: get_host_link_label(matched),
                });
            }
        }
    }

    for reference in &references {
        if let Some(matched) = find_host_by_label(hosts, reference) {
            return Some(NoteHostLinkOpenTarget::SavedHost {
                host_id: matched.id.clone(),
                label: get_host_link_label(matched),
            });
        }
    }

    None
}

pub fn is_supported_note_external_href(href: &str) -> bool {
    let trimmed = href.trim();
    if trimmed.is_empty() {
        return false;
    }
    let Ok(parsed) = url::Url::parse(trimmed) else {
        return false;
    };
    match parsed.scheme().to_ascii_lowercase().as_str() {
        "http" | "https" => parsed.host_str().is_some_and(|h| !h.is_empty()),
        "mailto" => !parsed.path().trim().is_empty(),
        _ => false,
    }
}

pub fn classify_note_link_action(
    hosts: &[NoteHostCandidate],
    href: &str,
    label: Option<&str>,
) -> Option<NoteLinkTarget> {
    if let Some(host_target) = build_ssh_note_link_open_host(hosts, href, label) {
        return Some(NoteLinkTarget::Host(host_target));
    }
    if is_supported_note_external_href(href) {
        if let Ok(parsed) = url::Url::parse(href.trim()) {
            return Some(NoteLinkTarget::ExternalUrl(parsed.to_string()));
        }
    }
    None
}

use netcatty_notes_core::{
    extract_note_headings, normalize_note_heading_text, parse_inline_spans, parse_markdown_blocks,
    InlineSpan, MarkdownBlock, NoteHeadingItem,
};

