//! Device-local UI chrome sizing preferences (top tabs, terminal header, workspace session list).
//!
//! Stored in `SettingsDiskEnvelope.local_ui` so each display/device can keep its own
//! chrome readability scale without overwriting other devices via cloud sync or
//! affecting terminal / editor / Settings body fonts.

use serde::{Deserialize, Serialize};

pub const UI_CHROME_SIZING_STORAGE_KEY: &str = "netcatty_ui_chrome_sizing_v1";

pub const DEFAULT_TOP_TAB_FONT_SIZE: f32 = 12.0;
pub const MIN_TOP_TAB_FONT_SIZE: f32 = 10.0;
pub const MAX_TOP_TAB_FONT_SIZE: f32 = 20.0;

pub const DEFAULT_TOP_TAB_ICON_SIZE: f32 = 14.0;
pub const MIN_TOP_TAB_ICON_SIZE: f32 = 12.0;
pub const MAX_TOP_TAB_ICON_SIZE: f32 = 24.0;

pub const DEFAULT_SECONDARY_FONT_SIZE: f32 = 11.0;
pub const MIN_SECONDARY_FONT_SIZE: f32 = 10.0;
pub const MAX_SECONDARY_FONT_SIZE: f32 = 18.0;

pub const DEFAULT_SECONDARY_ICON_SIZE: f32 = 12.0;
pub const MIN_SECONDARY_ICON_SIZE: f32 = 10.0;
pub const MAX_SECONDARY_ICON_SIZE: f32 = 20.0;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiChromeSizing {
    #[serde(default = "default_top_tab_font_size")]
    pub top_tab_font_size: f32,
    #[serde(default = "default_top_tab_icon_size")]
    pub top_tab_icon_size: f32,
    #[serde(default = "default_true")]
    pub sync_secondary_chrome: bool,
    #[serde(default = "default_secondary_font_size")]
    pub secondary_font_size: f32,
    #[serde(default = "default_secondary_icon_size")]
    pub secondary_icon_size: f32,
}

fn default_top_tab_font_size() -> f32 {
    DEFAULT_TOP_TAB_FONT_SIZE
}

fn default_top_tab_icon_size() -> f32 {
    DEFAULT_TOP_TAB_ICON_SIZE
}

fn default_secondary_font_size() -> f32 {
    DEFAULT_SECONDARY_FONT_SIZE
}

fn default_secondary_icon_size() -> f32 {
    DEFAULT_SECONDARY_ICON_SIZE
}

fn default_true() -> bool {
    true
}

fn clamp_px(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.round().clamp(min, max)
    } else {
        fallback
    }
}

impl Default for UiChromeSizing {
    fn default() -> Self {
        Self {
            top_tab_font_size: DEFAULT_TOP_TAB_FONT_SIZE,
            top_tab_icon_size: DEFAULT_TOP_TAB_ICON_SIZE,
            sync_secondary_chrome: true,
            secondary_font_size: DEFAULT_SECONDARY_FONT_SIZE,
            secondary_icon_size: DEFAULT_SECONDARY_ICON_SIZE,
        }
    }
}

impl UiChromeSizing {
    pub fn sanitized(self) -> Self {
        Self {
            top_tab_font_size: clamp_px(
                self.top_tab_font_size,
                MIN_TOP_TAB_FONT_SIZE,
                MAX_TOP_TAB_FONT_SIZE,
                DEFAULT_TOP_TAB_FONT_SIZE,
            ),
            top_tab_icon_size: clamp_px(
                self.top_tab_icon_size,
                MIN_TOP_TAB_ICON_SIZE,
                MAX_TOP_TAB_ICON_SIZE,
                DEFAULT_TOP_TAB_ICON_SIZE,
            ),
            sync_secondary_chrome: self.sync_secondary_chrome,
            secondary_font_size: clamp_px(
                self.secondary_font_size,
                MIN_SECONDARY_FONT_SIZE,
                MAX_SECONDARY_FONT_SIZE,
                DEFAULT_SECONDARY_FONT_SIZE,
            ),
            secondary_icon_size: clamp_px(
                self.secondary_icon_size,
                MIN_SECONDARY_ICON_SIZE,
                MAX_SECONDARY_ICON_SIZE,
                DEFAULT_SECONDARY_ICON_SIZE,
            ),
        }
    }

    pub fn is_default(self) -> bool {
        self.sanitized() == Self::default()
    }

    pub fn top_tab_font_size(self) -> f32 {
        self.sanitized().top_tab_font_size
    }

    pub fn top_tab_icon_size(self) -> f32 {
        self.sanitized().top_tab_icon_size
    }

    pub fn top_tab_avatar_size(self) -> f32 {
        (self.top_tab_icon_size() + 2.0).round()
    }

    pub fn top_tab_close_icon_size(self) -> f32 {
        (self.top_tab_icon_size() - 2.0).clamp(10.0, 20.0)
    }

    pub fn top_tab_height(self) -> f32 {
        28.0_f32
            .max((self.top_tab_font_size() + 14.0).round())
            .max((self.top_tab_icon_size() + 12.0).round())
    }

    pub fn top_bar_height(self, remove_drag_area: bool, windows: bool) -> f32 {
        let tab_h = self.top_tab_height();
        if remove_drag_area && windows {
            tab_h
        } else {
            tab_h + 8.0
        }
    }

    pub fn utility_button_size(self) -> f32 {
        self.top_tab_height()
    }

    pub fn utility_icon_size(self) -> f32 {
        (self.top_tab_icon_size() + 2.0).clamp(12.0, 24.0)
    }

    pub fn effective_secondary_font_size(self) -> f32 {
        let s = self.sanitized();
        if s.sync_secondary_chrome {
            (DEFAULT_SECONDARY_FONT_SIZE + (s.top_tab_font_size - DEFAULT_TOP_TAB_FONT_SIZE))
                .round()
                .clamp(MIN_SECONDARY_FONT_SIZE, MAX_SECONDARY_FONT_SIZE)
        } else {
            s.secondary_font_size
        }
    }

    pub fn effective_secondary_icon_size(self) -> f32 {
        let s = self.sanitized();
        if s.sync_secondary_chrome {
            (DEFAULT_SECONDARY_ICON_SIZE + (s.top_tab_icon_size - DEFAULT_TOP_TAB_ICON_SIZE))
                .round()
                .clamp(MIN_SECONDARY_ICON_SIZE, MAX_SECONDARY_ICON_SIZE)
        } else {
            s.secondary_icon_size
        }
    }

    pub fn terminal_topbar_height(self) -> f32 {
        28.0_f32
            .max((self.effective_secondary_font_size() + 15.0).round())
            .max((self.effective_secondary_icon_size() + 14.0).round())
    }

    pub fn terminal_topbar_button_size(self) -> f32 {
        (self.terminal_topbar_height() - 4.0).max(24.0)
    }

    pub fn terminal_topbar_mini_icon_size(self) -> f32 {
        (self.effective_secondary_icon_size() - 2.0).clamp(10.0, 18.0)
    }

    pub fn terminal_topbar_mini_button_size(self) -> f32 {
        (self.terminal_topbar_mini_icon_size() + 4.0).max(14.0)
    }

    pub fn focus_row_title_size(self) -> f32 {
        (self.effective_secondary_font_size() + 1.0).clamp(11.0, 19.0)
    }

    pub fn focus_row_subtitle_size(self) -> f32 {
        (self.effective_secondary_font_size() - 1.0).clamp(9.0, 16.0)
    }

    pub fn focus_row_icon_size(self) -> f32 {
        (self.effective_secondary_icon_size() + 2.0).clamp(12.0, 22.0)
    }

    pub fn focus_row_avatar_size(self) -> f32 {
        (24.0 + (self.effective_secondary_icon_size() - DEFAULT_SECONDARY_ICON_SIZE))
            .round()
            .clamp(20.0, 34.0)
    }

    pub fn root_tab_label_max_width(self) -> f32 {
        (72.0 * (self.top_tab_font_size() / DEFAULT_TOP_TAB_FONT_SIZE))
            .round()
            .max(72.0)
    }

    pub fn tab_extra_width(self) -> f32 {
        ((self.top_tab_font_size() - DEFAULT_TOP_TAB_FONT_SIZE).max(0.0) * 6.0
            + (self.top_tab_icon_size() - DEFAULT_TOP_TAB_ICON_SIZE).max(0.0) * 1.5)
            .round()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_matches_legacy_hardcoded_chrome_pixels() {
        let s = UiChromeSizing::default();
        assert!(s.is_default());
        assert_eq!(s.top_tab_font_size(), 12.0);
        assert_eq!(s.top_tab_icon_size(), 14.0);
        assert_eq!(s.top_tab_avatar_size(), 16.0);
        assert_eq!(s.top_tab_close_icon_size(), 12.0);
        assert_eq!(s.top_tab_height(), 28.0);
        assert_eq!(s.top_bar_height(false, false), 36.0);
        assert_eq!(s.top_bar_height(false, true), 36.0);
        assert_eq!(s.top_bar_height(true, false), 36.0);
        assert_eq!(s.top_bar_height(true, true), 28.0);
        assert_eq!(s.utility_button_size(), 28.0);
        assert_eq!(s.utility_icon_size(), 16.0);
        assert_eq!(s.effective_secondary_font_size(), 11.0);
        assert_eq!(s.effective_secondary_icon_size(), 12.0);
        assert_eq!(s.terminal_topbar_height(), 28.0);
        assert_eq!(s.terminal_topbar_button_size(), 24.0);
        assert_eq!(s.terminal_topbar_mini_icon_size(), 10.0);
        assert_eq!(s.terminal_topbar_mini_button_size(), 14.0);
        assert_eq!(s.focus_row_title_size(), 12.0);
        assert_eq!(s.focus_row_subtitle_size(), 10.0);
        assert_eq!(s.focus_row_icon_size(), 14.0);
        assert_eq!(s.focus_row_avatar_size(), 24.0);
        assert_eq!(s.root_tab_label_max_width(), 72.0);
        assert_eq!(s.tab_extra_width(), 0.0);
    }

    #[test]
    fn enlarged_top_tabs_expand_heights_and_sync_secondary_chrome() {
        let s = UiChromeSizing {
            top_tab_font_size: 16.0,
            top_tab_icon_size: 20.0,
            sync_secondary_chrome: true,
            ..Default::default()
        };
        assert!(!s.is_default());
        assert_eq!(s.top_tab_height(), 32.0);
        assert_eq!(s.top_bar_height(false, true), 40.0);
        assert_eq!(s.top_bar_height(true, true), 32.0);
        assert_eq!(s.effective_secondary_font_size(), 15.0);
        assert_eq!(s.effective_secondary_icon_size(), 18.0);
        assert_eq!(s.terminal_topbar_height(), 32.0);
        assert_eq!(s.focus_row_title_size(), 16.0);
    }

    #[test]
    fn unsynced_secondary_chrome_uses_independent_values_and_clamps() {
        let s = UiChromeSizing {
            top_tab_font_size: 99.0,
            top_tab_icon_size: -5.0,
            sync_secondary_chrome: false,
            secondary_font_size: 14.0,
            secondary_icon_size: 16.0,
        };
        assert_eq!(s.top_tab_font_size(), MAX_TOP_TAB_FONT_SIZE);
        assert_eq!(s.top_tab_icon_size(), MIN_TOP_TAB_ICON_SIZE);
        assert_eq!(s.effective_secondary_font_size(), 14.0);
        assert_eq!(s.effective_secondary_icon_size(), 16.0);
        assert_eq!(s.terminal_topbar_height(), 30.0);
    }

    #[test]
    fn serde_round_trip_and_missing_fields_default() {
        let parsed: UiChromeSizing = serde_json::from_str("{}").unwrap();
        assert_eq!(parsed, UiChromeSizing::default());
        let custom = UiChromeSizing {
            top_tab_font_size: 15.0,
            top_tab_icon_size: 18.0,
            sync_secondary_chrome: false,
            secondary_font_size: 13.0,
            secondary_icon_size: 15.0,
        };
        let json = serde_json::to_string(&custom).unwrap();
        let back: UiChromeSizing = serde_json::from_str(&json).unwrap();
        assert_eq!(back, custom);
    }
}
