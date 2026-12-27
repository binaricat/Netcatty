//! Site icons are device-local. A shared bookmark can display a different
//! image for the same origin on each host, even while using a custom icon.
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};

/// Shared by the text icon editors and the on-disk site icon store.
pub fn glyph(value: &str) -> String {
    super::limited(value.trim_matches(crate::collation::js_whitespace), 4)
}

pub fn color(value: &str) -> &str {
    if value.len() == 7
        && value.starts_with('#')
        && value[1..].bytes().all(|b| b.is_ascii_hexdigit())
    {
        value
    } else {
        "#247969"
    }
}

pub fn valid_image(value: &str) -> bool {
    let Some((mime, content)) = value.split_once(";base64,") else {
        return false;
    };
    matches!(
        mime,
        "data:image/png"
            | "data:image/jpeg"
            | "data:image/webp"
            | "data:image/gif"
            | "data:image/x-icon"
            | "data:image/vnd.microsoft.icon"
    ) && !content.is_empty()
        && content.len() <= 87384
        && STANDARD
            .decode(content)
            .is_ok_and(|bytes| bytes.len() <= 64 * 1024)
}

pub fn origin(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    matches!(parsed.scheme(), "http" | "https").then(|| parsed.origin().ascii_serialization())
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct SiteIcon {
    pub host_id: String,
    pub origin: String,
    pub mode: String,
    pub data_url: Option<String>,
    pub glyph: String,
    pub color: String,
}

impl SiteIcon {
    pub fn normalized(mut self) -> Option<Self> {
        self.host_id = super::limited(&self.host_id, 256);
        self.origin = origin(&self.origin)?;
        self.data_url = self.data_url.filter(|s| valid_image(s));
        self.glyph = glyph(&self.glyph);
        if self.host_id.is_empty() || (self.glyph.is_empty() && self.data_url.is_none()) {
            return None;
        }
        self.color = color(&self.color).into();
        if self.mode != "custom" {
            self.mode = "auto".into();
        }
        Some(self)
    }
}

#[test]
fn site_icon_glyph_uses_javascript_whitespace_and_four_utf16_units() {
    let icon = |glyph: &str| {
        SiteIcon {
            host_id: "local".into(),
            origin: "https://example.test/path".into(),
            glyph: glyph.into(),
            ..Default::default()
        }
        .normalized()
    };
    assert!(icon("\u{feff}  ").is_none());
    assert_eq!(icon("\u{feff} 北🌲京X").unwrap().glyph, "北🌲京");
    assert_eq!(icon("\u{85}x").unwrap().glyph, "\u{85}x");
}
