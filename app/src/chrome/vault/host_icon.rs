//! Official `HostIconPicker` (`domain/hostIcon.ts` & `components/HostIconPicker.tsx`).
//!
//! 20 curated host icon glyphs + 16 preset colors + custom `#RRGGBB` hex, with
//! Brand (29 official distro/vendor SVGs) vs Type (20 icon glyphs) tabbed picker.

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::chrome::distro_avatar::AvatarSize;
use crate::theme::NetcattyTokens;

pub use netcatty_domain::models::HostIconId;
use netcatty_domain::models::{Host, HostIconColorId, HostIconColorMode, HostIconMode};
pub trait HostIconPresentation {
    fn id(self) -> &'static str;
    fn label(self) -> &'static str;
    fn icon_name(self) -> IconName;
    fn default_color_id(self) -> &'static str;
}

impl HostIconPresentation for HostIconId {
    fn id(self) -> &'static str {
        match self {
            Self::Server => "server",
            Self::Terminal => "terminal",
            Self::Database => "database",
            Self::Cloud => "cloud",
            Self::Router => "router",
            Self::Shield => "shield",
            Self::Code => "code",
            Self::Box => "box",
            Self::Globe => "globe",
            Self::Cpu => "cpu",
            Self::HardDrive => "hard-drive",
            Self::Network => "network",
            Self::Wifi => "wifi",
            Self::Lock => "lock",
            Self::Key => "key",
            Self::Monitor => "monitor",
            Self::Container => "container",
            Self::Activity => "activity",
            Self::Zap => "zap",
            Self::ServerCog => "server-cog",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Server => "Server",
            Self::Terminal => "Terminal",
            Self::Database => "Database",
            Self::Cloud => "Cloud",
            Self::Router => "Router",
            Self::Shield => "Shield",
            Self::Code => "Code",
            Self::Box => "Box",
            Self::Globe => "Globe",
            Self::Cpu => "CPU",
            Self::HardDrive => "Hard Drive",
            Self::Network => "Network",
            Self::Wifi => "Wi-Fi",
            Self::Lock => "Lock",
            Self::Key => "Key",
            Self::Monitor => "Monitor",
            Self::Container => "Container",
            Self::Activity => "Activity",
            Self::Zap => "Zap",
            Self::ServerCog => "Server Cog",
        }
    }

    fn icon_name(self) -> IconName {
        match self {
            Self::Server => IconName::Server,
            Self::Terminal => IconName::SquareTerminal,
            Self::Database => IconName::Database,
            Self::Cloud => IconName::Cloud,
            Self::Router => IconName::Router,
            Self::Shield => IconName::Shield,
            Self::Code => IconName::CodeXml,
            Self::Box => IconName::Box,
            Self::Globe => IconName::Earth,
            Self::Cpu => IconName::Cpu,
            Self::HardDrive => IconName::HardDrive,
            Self::Network => IconName::Network,
            Self::Wifi => IconName::Wifi,
            Self::Lock => IconName::Lock,
            Self::Key => IconName::KeyRound,
            Self::Monitor => IconName::Monitor,
            Self::Container => IconName::Container,
            Self::Activity => IconName::Activity,
            Self::Zap => IconName::Zap,
            Self::ServerCog => IconName::ServerCog,
        }
    }

    fn default_color_id(self) -> &'static str {
        match self {
            Self::Server => "blue",
            Self::Terminal => "slate",
            Self::Database => "cyan",
            Self::Cloud => "sky",
            Self::Router => "orange",
            Self::Shield => "green",
            Self::Code => "violet",
            Self::Box => "amber",
            Self::Globe => "teal",
            Self::Cpu => "indigo",
            Self::HardDrive => "zinc",
            Self::Network => "lime",
            Self::Wifi => "purple",
            Self::Lock => "rose",
            Self::Key => "amber",
            Self::Monitor => "sky",
            Self::Container => "teal",
            Self::Activity => "red",
            Self::Zap => "orange",
            Self::ServerCog => "slate",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostIconColorSpec {
    pub id: &'static str,
    pub stored: HostIconColorId,
    pub label: &'static str,
    pub hex: u32,
}

/// Exact 16 official `HOST_ICON_COLORS` from `domain/hostIcon.ts`.
pub const HOST_ICON_COLORS: &[HostIconColorSpec] = &[
    HostIconColorSpec {
        id: "blue",
        stored: HostIconColorId::Blue,
        label: "Blue",
        hex: 0x2563EB,
    },
    HostIconColorSpec {
        id: "green",
        stored: HostIconColorId::Green,
        label: "Green",
        hex: 0x16A34A,
    },
    HostIconColorSpec {
        id: "red",
        stored: HostIconColorId::Red,
        label: "Red",
        hex: 0xDC2626,
    },
    HostIconColorSpec {
        id: "amber",
        stored: HostIconColorId::Amber,
        label: "Amber",
        hex: 0xB45309,
    },
    HostIconColorSpec {
        id: "purple",
        stored: HostIconColorId::Purple,
        label: "Purple",
        hex: 0x9333EA,
    },
    HostIconColorSpec {
        id: "cyan",
        stored: HostIconColorId::Cyan,
        label: "Cyan",
        hex: 0x0891B2,
    },
    HostIconColorSpec {
        id: "orange",
        stored: HostIconColorId::Orange,
        label: "Orange",
        hex: 0xEA580C,
    },
    HostIconColorSpec {
        id: "slate",
        stored: HostIconColorId::Slate,
        label: "Slate",
        hex: 0x475569,
    },
    HostIconColorSpec {
        id: "violet",
        stored: HostIconColorId::Violet,
        label: "Violet",
        hex: 0x7C3AED,
    },
    HostIconColorSpec {
        id: "pink",
        stored: HostIconColorId::Pink,
        label: "Pink",
        hex: 0xDB2777,
    },
    HostIconColorSpec {
        id: "rose",
        stored: HostIconColorId::Rose,
        label: "Rose",
        hex: 0xE11D48,
    },
    HostIconColorSpec {
        id: "lime",
        stored: HostIconColorId::Lime,
        label: "Lime",
        hex: 0x65A30D,
    },
    HostIconColorSpec {
        id: "teal",
        stored: HostIconColorId::Teal,
        label: "Teal",
        hex: 0x0D9488,
    },
    HostIconColorSpec {
        id: "sky",
        stored: HostIconColorId::Sky,
        label: "Sky",
        hex: 0x0284C7,
    },
    HostIconColorSpec {
        id: "indigo",
        stored: HostIconColorId::Indigo,
        label: "Indigo",
        hex: 0x4F46E5,
    },
    HostIconColorSpec {
        id: "zinc",
        stored: HostIconColorId::Zinc,
        label: "Zinc",
        hex: 0x52525B,
    },
];

pub fn host_icon_color_hex(color_id: &str) -> u32 {
    HOST_ICON_COLORS
        .iter()
        .find(|c| c.id == color_id)
        .map(|c| c.hex)
        .unwrap_or(HOST_ICON_COLORS[0].hex)
}

pub fn parse_hex_color(input: &str) -> Option<u32> {
    let hex = input.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostIconPickerState {
    pub source_manual: bool,
    pub use_custom_type: bool,
    pub icon_id: HostIconId,
    pub color_manual: bool,
    pub color_id: &'static str,
    pub custom_hex: String,
    pub dropdown_tab_type: bool,
    pub choice_edited: bool,
}

impl Default for HostIconPickerState {
    fn default() -> Self {
        Self {
            source_manual: false,
            use_custom_type: false,
            icon_id: HostIconId::Server,
            color_manual: false,
            color_id: "blue",
            custom_hex: String::new(),
            dropdown_tab_type: false,
            choice_edited: false,
        }
    }
}

impl HostIconPickerState {
    pub fn from_host(host: &Host) -> Self {
        let custom = host.icon_mode == Some(HostIconMode::Custom);
        let hex = host
            .icon_color_custom
            .as_deref()
            .filter(|v| parse_hex_color(v).is_some())
            .unwrap_or_default();
        let color_manual = host.icon_color_mode == Some(HostIconColorMode::Manual)
            || (host.icon_color_mode != Some(HostIconColorMode::Auto)
                && (host.icon_color.is_some() || !hex.is_empty()));
        Self {
            source_manual: host.distro_mode.as_deref() == Some("manual") || custom,
            use_custom_type: custom,
            icon_id: host.icon_id.unwrap_or(HostIconId::Server),
            color_manual,
            color_id: HOST_ICON_COLORS
                .iter()
                .find(|c| Some(c.stored) == host.icon_color)
                .map_or("blue", |c| c.id),
            custom_hex: if color_manual {
                hex.into()
            } else {
                String::new()
            },
            dropdown_tab_type: custom,
            ..Self::default()
        }
    }

    pub fn write_changes(
        &self,
        initial: &Self,
        brand: &str,
        original_brand: &str,
        host: &mut Host,
    ) {
        if (
            self.source_manual,
            self.use_custom_type,
            self.icon_id,
            brand,
        ) != (
            initial.source_manual,
            initial.use_custom_type,
            initial.icon_id,
            original_brand,
        ) {
            host.distro_mode = Some(if self.source_manual { "manual" } else { "auto" }.into());
            host.icon_mode =
                (self.source_manual && self.use_custom_type).then_some(HostIconMode::Custom);
            host.icon_id = host.icon_mode.map(|_| self.icon_id);
            if brand != original_brand
                || (self.source_manual && (!initial.source_manual || !self.use_custom_type))
            {
                host.manual_distro = Some(brand.into());
            }
        }
        let color_changed = (self.color_manual, self.color_id, &self.custom_hex)
            != (initial.color_manual, initial.color_id, &initial.custom_hex);
        if color_changed {
            host.icon_color_mode = self.color_manual.then_some(HostIconColorMode::Manual);
            host.icon_color_custom = (self.color_manual
                && parse_hex_color(&self.custom_hex).is_some())
            .then(|| self.custom_hex.clone());
            host.icon_color = if self.color_manual && host.icon_color_custom.is_none() {
                HOST_ICON_COLORS
                    .iter()
                    .find(|c| c.id == self.color_id)
                    .map(|c| c.stored)
            } else {
                None
            };
        }
        if color_changed
            || self.source_manual != initial.source_manual
            || self.use_custom_type != initial.use_custom_type
        {
            host.icon_mode = if self.source_manual && self.use_custom_type {
                Some(HostIconMode::Custom)
            } else {
                self.color_manual.then_some(HostIconMode::Auto)
            };
        }
    }

    pub fn effective_color_hex(&self) -> u32 {
        if self.color_manual {
            if let Some(hex) = parse_hex_color(&self.custom_hex) {
                return hex;
            }
            return host_icon_color_hex(self.color_id);
        }
        host_icon_color_hex(self.icon_id.default_color_id())
    }
}

#[derive(Debug, Clone)]
pub enum HostIconPickerAction {
    SetSourceManual(bool),
    SetDropdownTabType(bool),
    SelectBrand(String),
    SelectType(HostIconId),
    SetColorManual(bool),
    SelectPresetColor(&'static str),
    ApplyCustomHex(String),
}

mod picker;
pub use picker::render_host_icon_picker;

#[derive(IntoElement)]
struct HostHexField {
    color: String,
    ui: netcatty_ui::tokens::UiTokens,
    choose: std::rc::Rc<dyn Fn(String, &mut Window, &mut App)>,
}
impl RenderOnce for HostHexField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (swatch, hex) = crate::theme::custom_theme_modal::editable_color(
            "host-icon-color".into(),
            "host-icon-field-swatch".into(),
            "host-icon-field-hex".into(),
            netcatty_ui::i18n::Messages::current(cx).text("hostDetails.icon.color.custom"),
            self.color,
            false,
            netcatty_forms::NcInputSize::Compact,
            |raw| parse_hex_color(raw).map(|_| raw.to_owned()),
            self.choose,
            &self.ui,
            window,
            cx,
        );
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(swatch)
            .child(hex)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        host_icon_color_hex, parse_hex_color, HostIconId, HostIconPresentation, HOST_ICON_COLORS,
    };

    #[test]
    fn official_20_host_icons_and_16_colors_match_domain() {
        assert_eq!(HostIconId::ALL.len(), 20);
        assert_eq!(HOST_ICON_COLORS.len(), 16);
        assert_eq!(host_icon_color_hex("blue"), 0x2563EB);
        assert_eq!(host_icon_color_hex("zinc"), 0x52525B);
        assert_eq!(parse_hex_color("#0EA5E9"), Some(0x0EA5E9));
        assert_eq!(parse_hex_color("#zzzzzz"), None);
        assert_eq!(parse_hex_color(" #123456"), None);
        assert_eq!(parse_hex_color("0EA5E9"), None);

        for icon in HostIconId::ALL {
            let def_color = icon.default_color_id();
            assert!(
                HOST_ICON_COLORS.iter().any(|c| c.id == def_color),
                "missing default color {def_color} for {:?}",
                icon
            );
        }
    }
}
