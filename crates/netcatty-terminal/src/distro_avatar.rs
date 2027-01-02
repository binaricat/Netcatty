//! Shared distro/OS avatar badge helper (`DistroAvatar.tsx` equivalent).
//!
//! Official `DistroAvatar.tsx` renders distro/OS SVG silhouettes from
//! `public/distro/*.svg` on brand-color rounded-rect backgrounds:
//! - `Xs`:   `16x16` (`h-4 w-4`), `rounded-[4px]`, icon `10x10` (`h-2.5 w-2.5`)
//!           — used in top session tabs (`TopTabItems.tsx`) and the 28px-row
//!           terminal host tree sidebar (`TerminalHostTreeSidebar.tsx:479`).
//! - `Tree`: `24x24` (`h-6 w-6`), `rounded-[6px]`, icon `14x14` (`h-3.5 w-3.5`)
//!           — used in the 40px-row vault host tree (`HostTreeView.tsx:885`).
//!
//! GPUI renders `svg()` as an alpha mask tinted by `text_color`, so setting
//! `.text_color(white())` produces the exact white silhouette of official CSS
//! `object-contain invert brightness-0`. `h3c` is the sole uninverted exception
//! (`#CF0A2C` red mark at `80%` width on a white badge). Missing/unknown keys
//! fall back to Lucide `Server` using the active primary theme colors.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme, Icon};
use gpui_kit::*;

/// Tailwind `bg-slate-600` (`#475569`), official `DISTRO_COLORS.default`.
pub const DEFAULT_DISTRO_BG_HEX: u32 = 0x475569;
/// Official `h3c.svg` brand red fill (`#CF0A2C`), kept uninverted on white.
const H3C_LOGO_RED_HEX: u32 = 0xCF0A2C;
/// Tailwind `bg-amber-600` (`#D97706`) for serial protocol hosts (`Usb` icon).
const SERIAL_BADGE_BG_HEX: u32 = 0xD97706;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AvatarSize {
    /// `h-4 w-4` (`16x16`), `rounded-[4px]`, icon `h-2.5 w-2.5` (`10px`)
    Xs,
    /// `h-5 w-5` (`20x20`), `rounded-[5px]`, icon `h-3 w-3` (`12px`)
    #[allow(dead_code)]
    Sm,
    /// `h-6 w-6` (`24x24`), `rounded-[6px]`, icon `h-3.5 w-3.5` (`14px`)
    Tree,
    /// `h-8 w-8` (`32x32`), `rounded-lg` (`8px`), icon `h-4 w-4` (`16px`)
    /// — used in remote-desktop connecting/disconnected overlays (`DistroAvatar.tsx`).
    Md,
    /// `h-9 w-9` (`36x36`), `rounded-[10px]`, icon `h-5 w-5` (`20px`)
    #[allow(dead_code)]
    Log,
    /// `h-11 w-11` (`44x44`), `rounded-xl` (`12px`), icon `h-5 w-5` (`20px`)
    /// — used in vault grid cards and list rows (`VaultHostCard.tsx:277`).
    Lg,
    /// Custom square edge size in logical pixels for dynamically sized chrome bars.
    Custom(u16),
}

impl AvatarSize {
    pub const fn edge_px(self) -> f32 {
        match self {
            Self::Xs => 16.0,
            Self::Sm => 20.0,
            Self::Tree => 24.0,
            Self::Md => 32.0,
            Self::Log => 36.0,
            Self::Lg => 44.0,
            Self::Custom(px) => px as f32,
        }
    }

    pub const fn radius_px(self) -> f32 {
        match self {
            Self::Xs => 4.0,
            Self::Sm => 5.0,
            Self::Tree => 6.0,
            Self::Md => 8.0,
            Self::Log => 10.0,
            Self::Lg => 12.0,
            Self::Custom(px) => (px as f32) * 0.25,
        }
    }

    pub const fn icon_px(self) -> f32 {
        match self {
            Self::Xs => 10.0,
            Self::Sm => 12.0,
            Self::Tree => 14.0,
            Self::Md => 16.0,
            Self::Log => 20.0,
            Self::Lg => 20.0,
            Self::Custom(px) => (px as f32) * 0.625,
        }
    }
}

/// Resolved visual plan for `DistroAvatar` (`components/DistroAvatar.tsx:129-192`),
/// allowing deterministic unit testing mirroring `DistroAvatar.test.tsx`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedHostAvatar {
    Serial {
        bg_hex: u32,
    },
    CustomIcon {
        icon: IconName,
        bg_hex: u32,
    },
    DistroLogo {
        key: &'static str,
        logo_path: &'static str,
        bg_hex: u32,
        uninverted_h3c: bool,
    },
    Fallback,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct HostAvatarOverride {
    /// When `Some(icon)`, renders the custom Lucide glyph instead of the distro SVG
    /// (`iconMode === "custom"` in `DistroAvatar.tsx:146`).
    pub custom_icon: Option<IconName>,
    /// Optional custom background color hex (`#RRGGBB` as `0xRRGGBB`). Applied both in
    /// `iconMode === "custom"` and `iconMode === "auto"` (`DistroAvatar.tsx:145-170`).
    pub custom_color_hex: Option<u32>,
}

/// Pure resolver implementing the exact precedence in `components/DistroAvatar.tsx`:
/// 1. Serial protocol always renders the amber USB badge (even if custom icon is set).
/// 2. Custom icon (`iconMode === "custom"`) overrides distro logo + color.
/// 3. Known distro logo renders with optional custom color override (`h3c` stays uninverted).
/// 4. The generic server takes its foreground and background from the active theme.
pub fn resolve_host_avatar(
    distro: Option<&str>,
    protocol: Option<&str>,
    override_cfg: Option<HostAvatarOverride>,
) -> ResolvedHostAvatar {
    if protocol.is_some_and(|p| p.eq_ignore_ascii_case("serial")) {
        return ResolvedHostAvatar::Serial {
            bg_hex: SERIAL_BADGE_BG_HEX,
        };
    }

    if let Some(ov) = override_cfg {
        if let Some(icon) = ov.custom_icon {
            return ResolvedHostAvatar::CustomIcon {
                icon,
                bg_hex: ov.custom_color_hex.unwrap_or(0x2563EB),
            };
        }
    }

    if let Some(spec) = distro.and_then(lookup_distro) {
        if let Some(logo_path) = spec.logo_path {
            let bg_hex = override_cfg
                .and_then(|ov| ov.custom_color_hex)
                .unwrap_or(spec.bg_hex);
            return ResolvedHostAvatar::DistroLogo {
                key: spec.key,
                logo_path,
                bg_hex,
                uninverted_h3c: spec.key == "h3c",
            };
        }
    }

    ResolvedHostAvatar::Fallback
}

#[derive(Debug, Clone, Copy)]
pub struct DistroSpec {
    pub key: &'static str,
    pub logo_path: Option<&'static str>,
    pub bg_hex: u32,
}

/// Complete mapping of official `DISTRO_LOGOS` + `DISTRO_COLORS` from
/// `netcatty-ref/components/DistroAvatar.tsx`.
pub const DISTRO_SPECS: &[DistroSpec] = &[
    // Linux distributions
    DistroSpec {
        key: "ubuntu",
        logo_path: Some("distro/ubuntu.svg"),
        bg_hex: 0xE95420,
    },
    DistroSpec {
        key: "debian",
        logo_path: Some("distro/debian.svg"),
        bg_hex: 0xA81D33,
    },
    DistroSpec {
        key: "centos",
        logo_path: Some("distro/centos.svg"),
        bg_hex: 0x9C27B0,
    },
    DistroSpec {
        key: "rocky",
        logo_path: Some("distro/rocky.svg"),
        bg_hex: 0x0B9B69,
    },
    DistroSpec {
        key: "fedora",
        logo_path: Some("distro/fedora.svg"),
        bg_hex: 0x3C6EB4,
    },
    DistroSpec {
        key: "arch",
        logo_path: Some("distro/arch.svg"),
        bg_hex: 0x1793D1,
    },
    DistroSpec {
        key: "alpine",
        logo_path: Some("distro/alpine.svg"),
        bg_hex: 0x0D597F,
    },
    DistroSpec {
        key: "amazon",
        logo_path: Some("distro/amazon.svg"),
        bg_hex: 0xFF9900,
    },
    DistroSpec {
        key: "opensuse",
        logo_path: Some("distro/opensuse.svg"),
        bg_hex: 0x73BA25,
    },
    DistroSpec {
        key: "redhat",
        logo_path: Some("distro/redhat.svg"),
        bg_hex: 0xEE0000,
    },
    DistroSpec {
        key: "oracle",
        logo_path: Some("distro/oracle.svg"),
        bg_hex: 0xC74634,
    },
    DistroSpec {
        key: "kali",
        logo_path: Some("distro/kali.svg"),
        bg_hex: 0x0F6DB3,
    },
    DistroSpec {
        key: "almalinux",
        logo_path: Some("distro/almalinux.svg"),
        bg_hex: 0x173B66,
    },
    DistroSpec {
        key: "alinux",
        logo_path: Some("distro/alinux.svg"),
        bg_hex: 0xFF6A00,
    },
    DistroSpec {
        key: "openeuler",
        logo_path: Some("distro/openeuler.svg"),
        bg_hex: 0x002FA7,
    },
    // OS-level logos (also used by local terminal tabs)
    DistroSpec {
        key: "macos",
        logo_path: Some("distro/macos.svg"),
        bg_hex: 0x333333,
    },
    DistroSpec {
        key: "freebsd",
        logo_path: Some("distro/freebsd.svg"),
        bg_hex: 0xAB2B28,
    },
    DistroSpec {
        key: "windows",
        logo_path: Some("distro/windows.svg"),
        bg_hex: 0x0078D4,
    },
    DistroSpec {
        key: "linux",
        logo_path: Some("distro/linux.svg"),
        bg_hex: 0x333333,
    },
    // Network device vendors
    DistroSpec {
        key: "cisco",
        logo_path: Some("distro/cisco.svg"),
        bg_hex: 0x1BA0D7,
    },
    DistroSpec {
        key: "juniper",
        logo_path: Some("distro/juniper.svg"),
        bg_hex: 0x0A6EB4,
    },
    DistroSpec {
        key: "huawei",
        logo_path: Some("distro/huawei.svg"),
        bg_hex: 0xCF0A2C,
    },
    DistroSpec {
        key: "h3c",
        logo_path: Some("distro/h3c.svg"),
        bg_hex: 0xFFFFFF,
    },
    DistroSpec {
        key: "hpe",
        logo_path: Some("distro/hpe.svg"),
        bg_hex: 0x01A982,
    },
    DistroSpec {
        key: "mikrotik",
        logo_path: Some("distro/mikrotik.svg"),
        bg_hex: 0x293239,
    },
    DistroSpec {
        key: "fortinet",
        logo_path: Some("distro/fortinet.svg"),
        bg_hex: 0xEE3124,
    },
    DistroSpec {
        key: "paloalto",
        logo_path: Some("distro/paloalto.svg"),
        bg_hex: 0xFA582D,
    },
    DistroSpec {
        key: "zyxel",
        logo_path: Some("distro/zyxel.svg"),
        bg_hex: 0x00497A,
    },
    DistroSpec {
        key: "ruijie",
        logo_path: None,
        bg_hex: 0xE60012,
    },
];

pub fn lookup_distro(distro: &str) -> Option<&'static DistroSpec> {
    let key = distro.trim();
    if key.is_empty() {
        return None;
    }
    DISTRO_SPECS
        .iter()
        .find(|spec| spec.key.eq_ignore_ascii_case(key))
}

#[allow(dead_code)]
pub fn distro_color(distro: Option<&str>) -> Hsla {
    let hex = distro
        .and_then(lookup_distro)
        .map(|spec| spec.bg_hex)
        .unwrap_or(DEFAULT_DISTRO_BG_HEX);
    rgb(hex).into()
}

/// Render an official rounded-rect distro/OS badge from a distro key (e.g. `"ubuntu"`).
///
/// Falls back to the themed Lucide `Server`
/// when the key is `None`, unknown, or has no bundled logo.
pub fn render_distro_badge(distro: Option<&str>, size: AvatarSize) -> impl IntoElement {
    render_host_distro_badge(distro, None, size)
}

/// Render a host avatar badge, handling `protocol == Some("serial")` (`Usb` on amber)
/// in addition to distro/OS SVG badges.
pub fn render_host_distro_badge(
    distro: Option<&str>,
    protocol: Option<&str>,
    size: AvatarSize,
) -> impl IntoElement {
    render_host_distro_badge_with_override(distro, protocol, None, size)
}

/// Render a host avatar badge with optional custom host icon / custom color override
/// matching `components/DistroAvatar.tsx:129-192`.
pub fn render_host_distro_badge_with_override(
    distro: Option<&str>,
    protocol: Option<&str>,
    override_cfg: Option<HostAvatarOverride>,
    size: AvatarSize,
) -> impl IntoElement {
    render_sized_host_badge(
        distro,
        protocol,
        override_cfg,
        size.edge_px(),
        size.radius_px(),
        size.icon_px(),
    )
}

pub(crate) fn render_sized_host_badge(
    distro: Option<&str>,
    protocol: Option<&str>,
    override_cfg: Option<HostAvatarOverride>,
    edge: f32,
    radius: f32,
    icon_px: f32,
) -> impl IntoElement {
    HostBadge {
        appearance: resolve_host_avatar(distro, protocol, override_cfg),
        edge,
        radius,
        icon_px,
    }
}

#[derive(IntoElement)]
struct HostBadge {
    appearance: ResolvedHostAvatar,
    edge: f32,
    radius: f32,
    icon_px: f32,
}

#[derive(Clone)]
enum CheckedLogo {
    Bundled(&'static str),
    Bytes(std::sync::Arc<[u8]>),
}

#[derive(Default)]
struct CheckedLogos {
    paths: std::collections::HashMap<&'static str, Option<CheckedLogo>>,
    source: Option<std::sync::Arc<dyn AssetSource>>,
}
impl Global for CheckedLogos {}

// GPUI's test dispatcher supplies an empty resource provider. Render the package resources
// through the same parser when a native window test supplies the actual application assets.
#[cfg(feature = "ui-tests")]
pub fn set_host_logo_test_assets(source: impl AssetSource, cx: &mut App) {
    cx.set_global(CheckedLogos {
        paths: Default::default(),
        source: Some(std::sync::Arc::new(source)),
    });
}

fn checked_logo(path: &'static str, cx: &mut App) -> Option<Svg> {
    let cached = cx.default_global::<CheckedLogos>().paths.get(path).cloned();
    let asset = if let Some(asset) = cached {
        asset
    } else {
        let override_source = cx.global::<CheckedLogos>().source.clone();
        let source = override_source.as_ref().unwrap_or(cx.asset_source());
        let loaded = source.load(path).ok().flatten().and_then(|data| {
            cx.svg_renderer().parse_svg(&data).ok()?;
            Some(if override_source.is_some() {
                CheckedLogo::Bytes(data.into_owned().into())
            } else {
                CheckedLogo::Bundled(path)
            })
        });
        cx.global_mut::<CheckedLogos>()
            .paths
            .insert(path, loaded.clone());
        loaded
    };
    asset.map(|logo| match logo {
        CheckedLogo::Bundled(path) => svg().path(path),
        CheckedLogo::Bytes(bytes) => svg().data(&bytes),
    })
}

fn fallback_badge(edge: f32, radius: f32, icon_px: f32, cx: &App) -> Div {
    badge_shell(edge, radius, cx.theme().primary)
        .debug_selector(|| "host-appearance-generic".into())
        .child(
            Icon::new(IconName::Server)
                .size(px(icon_px))
                .text_color(cx.theme().primary_foreground),
        )
}

impl RenderOnce for HostBadge {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            appearance,
            edge,
            radius,
            icon_px,
        } = self;
        match appearance {
            ResolvedHostAvatar::Serial { bg_hex } => {
                let dark = cx.theme().is_dark();
                badge_shell(
                    edge,
                    radius,
                    rgb(if dark { 0xFBBF24 } else { bg_hex }).into(),
                )
                .child(
                    Icon::new(IconName::Usb)
                        .size(px(icon_px))
                        .text_color(if dark { rgb(0x020617).into() } else { white() }),
                )
            }
            ResolvedHostAvatar::CustomIcon { icon, bg_hex } => {
                badge_shell(edge, radius, rgb(bg_hex).into())
                    .debug_selector(move || format!("host-appearance-{icon:?}-{bg_hex:06x}"))
                    .child(Icon::new(icon).size(px(icon_px)).text_color(white()))
            }
            ResolvedHostAvatar::DistroLogo {
                key,
                logo_path,
                bg_hex,
                uninverted_h3c,
            } => {
                let Some(image) = checked_logo(logo_path, cx) else {
                    return fallback_badge(edge, radius, icon_px, cx);
                };
                let bg: Hsla = rgb(bg_hex).into();
                let glyph = if uninverted_h3c {
                    // Official exception: `object-contain w-[80%]`, uninverted red on white.
                    let w = edge * 0.80;
                    let h = w * (151.0 / 363.0);
                    image
                        .w(px(w))
                        .h(px(h))
                        .flex_shrink_0()
                        .text_color(rgb(H3C_LOGO_RED_HEX))
                } else if key == "openeuler" {
                    // Tall viewBox (93x105): constrain width so height fits icon_px (`object-contain`).
                    let w = icon_px * (93.0 / 105.0);
                    image
                        .w(px(w))
                        .h(px(icon_px))
                        .flex_shrink_0()
                        .text_color(white())
                } else {
                    image
                        .w(px(icon_px))
                        .h(px(icon_px))
                        .flex_shrink_0()
                        .text_color(white())
                };
                badge_shell(edge, radius, bg)
                    .debug_selector(move || format!("host-brand-{key}-{bg_hex:06x}"))
                    .child(glyph)
            }
            ResolvedHostAvatar::Fallback => fallback_badge(edge, radius, icon_px, cx),
        }
    }
}

fn badge_shell(edge_px: f32, radius_px: f32, bg: Hsla) -> Div {
    div()
        .w(px(edge_px))
        .h(px(edge_px))
        .flex_shrink_0()
        .rounded(px(radius_px))
        .bg(bg)
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center()
}
