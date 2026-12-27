//! Based on `application/state/sftp/columnLayout.ts` and column helpers from
//! `components/sftp/utils.ts` (`sftp-826`).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SftpColumnKey {
    Name,
    Modified,
    Size,
    Type,
    Owner,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ColumnWidths {
    pub name: f32,
    pub modified: f32,
    pub size: f32,
    #[serde(rename = "type")]
    pub file_type: f32,
    pub owner: f32,
}

impl Default for ColumnWidths {
    fn default() -> Self {
        Self {
            name: 50.0,
            modified: 24.0,
            size: 7.0,
            file_type: 9.0,
            owner: 10.0,
        }
    }
}

impl SftpColumnKey {
    /// `fr` weight of the column's grid track (`columnLayout.ts` `ColumnWidths`).
    pub fn track_fr(self, widths: &ColumnWidths) -> f32 {
        match self {
            SftpColumnKey::Name => widths.name,
            SftpColumnKey::Modified => widths.modified,
            SftpColumnKey::Size => widths.size,
            SftpColumnKey::Type => widths.file_type,
            SftpColumnKey::Owner => widths.owner,
        }
    }

    // useSftpPaneSorting.ts uses an absolute offset from the initial mouse
    // press, not the last rendered cell boundary (which can be at its minimum).
    pub fn resized(self, mut widths: ColumnWidths, offset: f32) -> ColumnWidths {
        let (track, min, max) = match self {
            Self::Name => (&mut widths.name, 36., 78.),
            Self::Modified => (&mut widths.modified, 18., 42.),
            Self::Size => (&mut widths.size, 5., 16.),
            Self::Type => (&mut widths.file_type, 6., 18.),
            Self::Owner => (&mut widths.owner, 6., 20.),
        };
        *track = (*track + offset / 8.).clamp(min, max);
        widths
    }

    /// Native track minima for both headers and rows.
    pub fn track_min_px(self) -> f32 {
        match self {
            SftpColumnKey::Name => 140.0,
            SftpColumnKey::Modified => 0.0,
            SftpColumnKey::Size => 52.0,
            SftpColumnKey::Type => 64.0,
            SftpColumnKey::Owner => 56.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SftpColumnVisibility {
    pub name: bool,
    pub modified: bool,
    pub size: bool,
    #[serde(rename = "type")]
    pub file_type: bool,
    pub owner: bool,
}

pub const DEFAULT_SFTP_COLUMN_VISIBILITY: SftpColumnVisibility = SftpColumnVisibility {
    name: true,
    modified: true,
    size: true,
    file_type: true,
    owner: true,
};

impl Default for SftpColumnVisibility {
    fn default() -> Self {
        DEFAULT_SFTP_COLUMN_VISIBILITY
    }
}

impl SftpColumnVisibility {
    pub fn is_visible(self, key: SftpColumnKey) -> bool {
        match key {
            SftpColumnKey::Name => true,
            SftpColumnKey::Modified => self.modified,
            SftpColumnKey::Size => self.size,
            SftpColumnKey::Type => self.file_type,
            SftpColumnKey::Owner => self.owner,
        }
    }

    pub fn toggle(&mut self, key: SftpColumnKey) {
        match key {
            SftpColumnKey::Name => {}
            SftpColumnKey::Modified => self.modified = !self.modified,
            SftpColumnKey::Size => self.size = !self.size,
            SftpColumnKey::Type => self.file_type = !self.file_type,
            SftpColumnKey::Owner => self.owner = !self.owner,
        }
    }
}

pub fn normalize_sftp_column_visibility(value: Option<&serde_json::Value>) -> SftpColumnVisibility {
    let Some(serde_json::Value::Object(map)) = value else {
        return DEFAULT_SFTP_COLUMN_VISIBILITY;
    };
    SftpColumnVisibility {
        name: true,
        modified: map.get("modified").and_then(|v| v.as_bool()) != Some(false),
        size: map.get("size").and_then(|v| v.as_bool()) != Some(false),
        file_type: map.get("type").and_then(|v| v.as_bool()) != Some(false),
        owner: map.get("owner").and_then(|v| v.as_bool()) != Some(false),
    }
}

pub fn build_sftp_column_template(
    column_widths: &ColumnWidths,
    visible_columns: SftpColumnVisibility,
) -> String {
    let mut columns = vec![format!("minmax(140px, {}fr)", column_widths.name)];
    if visible_columns.modified {
        columns.push(format!("minmax(0, {}fr)", column_widths.modified));
    }
    if visible_columns.size {
        columns.push(format!("minmax({}px, {}fr)", SftpColumnKey::Size.track_min_px(), column_widths.size));
    }
    if visible_columns.file_type {
        columns.push(format!("minmax({}px, {}fr)", SftpColumnKey::Type.track_min_px(), column_widths.file_type));
    }
    if visible_columns.owner {
        columns.push(format!("minmax(56px, {}fr)", column_widths.owner));
    }
    columns.join(" ")
}

pub fn is_sftp_column_menu_key(key: &str, shift_key: bool) -> bool {
    key.eq_ignore_ascii_case("contextmenu") || key.eq_ignore_ascii_case("menu") || (key.eq_ignore_ascii_case("f10") && shift_key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_visibility_handles_invalid_and_partial_objects() {
        assert_eq!(normalize_sftp_column_visibility(None), DEFAULT_SFTP_COLUMN_VISIBILITY);
        assert_eq!(
            normalize_sftp_column_visibility(Some(&serde_json::json!(["bad"]))),
            DEFAULT_SFTP_COLUMN_VISIBILITY
        );

        let partial = serde_json::json!({
            "name": false,
            "modified": false,
            "owner": false,
        });
        let normalized = normalize_sftp_column_visibility(Some(&partial));
        assert!(normalized.name, "name column is always visible");
        assert!(!normalized.modified);
        assert!(normalized.size);
        assert!(normalized.file_type);
        assert!(!normalized.owner);
    }

    #[test]
    fn column_template_omits_hidden_columns() {
        let widths = ColumnWidths::default();
        let mut vis = DEFAULT_SFTP_COLUMN_VISIBILITY;
        vis.modified = false;
        vis.owner = false;
        assert_eq!(
            build_sftp_column_template(&widths, vis),
            "minmax(140px, 50fr) minmax(52px, 7fr) minmax(64px, 9fr)"
        );
    }

    #[test]
    fn column_menu_key_matches_context_menu_and_shift_f10() {
        assert!(is_sftp_column_menu_key("ContextMenu", false));
        assert!(is_sftp_column_menu_key("menu", false));
        assert!(is_sftp_column_menu_key("F10", true));
        assert!(!is_sftp_column_menu_key("F10", false));
    }
}
