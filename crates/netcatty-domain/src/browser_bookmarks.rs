//! Browser bookmark rules shared by persistence and the editable sidebar.
use crate::{BrowserBookmark, BrowserBookmarkIconMode, BrowserBookmarkScope, DomainError};

pub fn new_browser_bookmark(
    host: &str,
    shared: bool,
    title: &str,
    address: &str,
    now: i64,
) -> Result<BrowserBookmark, DomainError> {
    let url = url::Url::parse(address.trim())
        .map_err(|_| DomainError::Validation("Enter a valid HTTP or HTTPS address".into()))?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(DomainError::Validation(
            "Bookmarks require an HTTP or HTTPS address without credentials".into(),
        ));
    }
    if host.is_empty() && !shared {
        return Err(DomainError::Validation(
            "Host bookmark is missing its host".into(),
        ));
    }
    let title = limited(title.trim(), 120);
    let title = if title.is_empty() {
        url.host_str().unwrap_or_default().into()
    } else {
        title
    };
    Ok(BrowserBookmark {
        id: uuid::Uuid::new_v4().to_string(),
        icon: title.chars().next().unwrap_or('◇').to_string(),
        title,
        url: url.into(),
        scope: if shared {
            BrowserBookmarkScope::AllHosts
        } else {
            BrowserBookmarkScope::Host
        },
        host_id: (!shared).then(|| limited(host, 256)),
        icon_mode: Some(BrowserBookmarkIconMode::Auto),
        icon_data_url: None,
        color: "#247969".into(),
        order: 0,
        created_at: now,
        updated_at: now,
    })
}

pub mod icons;

/// Electron limits these by UTF-16 code units. Never split a scalar in half.
pub fn limited(value: &str, mut remaining: usize) -> String {
    value
        .chars()
        .take_while(|c| {
            let Some(next) = remaining.checked_sub(c.len_utf16()) else {
                return false;
            };
            remaining = next;
            true
        })
        .collect()
}
