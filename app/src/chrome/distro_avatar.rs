pub use netcatty_terminal::distro_avatar::*;

#[cfg(test)]
mod tests {
    use gpui_kit::AssetSource;
    use gpui_kit::assets::IconName;

    use super::{
        AvatarSize, DISTRO_SPECS, HostAvatarOverride, ResolvedHostAvatar, lookup_distro,
        resolve_host_avatar,
    };
    use crate::assets::AppAssets;

    #[test]
    fn every_official_logo_is_embedded_and_mapped() {
        let mut logo_count = 0;
        for spec in DISTRO_SPECS {
            assert!(lookup_distro(spec.key).is_some());
            if let Some(path) = spec.logo_path {
                logo_count += 1;
                let bytes = AppAssets
                    .load(path)
                    .unwrap_or_else(|e| panic!("failed to load {path}: {e}"))
                    .unwrap_or_else(|| panic!("missing embedded SVG for {path}"));
                assert!(!bytes.is_empty(), "empty SVG at {path}");
            }
        }
        assert_eq!(logo_count, 28);
        assert!(lookup_distro("unknown-os").is_none());
    }

    /// Ported from `components/DistroAvatar.test.tsx`.
    #[test]
    fn distro_avatar_precedence_and_sizes_match_official_tests() {
        // Custom host icon renders before distro color
        let custom = resolve_host_avatar(
            Some("ubuntu"),
            Some("ssh"),
            Some(HostAvatarOverride {
                custom_icon: Some(IconName::Database),
                custom_color_hex: Some(0x2563EB),
            }),
        );
        assert_eq!(
            custom,
            ResolvedHostAvatar::CustomIcon {
                icon: IconName::Database,
                bg_hex: 0x2563EB,
            }
        );

        // Serial hosts stay on amber USB icon even when custom icon is configured
        let serial = resolve_host_avatar(
            Some("ubuntu"),
            Some("serial"),
            Some(HostAvatarOverride {
                custom_icon: Some(IconName::Database),
                custom_color_hex: Some(0x2563EB),
            }),
        );
        assert_eq!(serial, ResolvedHostAvatar::Serial { bg_hex: 0xD97706 });

        // Auto icon mode keeps distro SVG while applying custom palette color
        let auto_color = resolve_host_avatar(
            Some("ubuntu"),
            Some("ssh"),
            Some(HostAvatarOverride {
                custom_icon: None,
                custom_color_hex: Some(0x2563EB),
            }),
        );
        assert_eq!(
            auto_color,
            ResolvedHostAvatar::DistroLogo {
                key: "ubuntu",
                logo_path: "distro/ubuntu.svg",
                bg_hex: 0x2563EB,
                uninverted_h3c: false,
            }
        );

        // H3C renders uninverted on white
        let h3c = resolve_host_avatar(Some("h3c"), Some("ssh"), None);
        assert_eq!(
            h3c,
            ResolvedHostAvatar::DistroLogo {
                key: "h3c",
                logo_path: "distro/h3c.svg",
                bg_hex: 0xFFFFFF,
                uninverted_h3c: true,
            }
        );

        // FreeBSD renders freebsd.svg
        let freebsd = resolve_host_avatar(Some("freebsd"), Some("ssh"), None);
        assert_eq!(
            freebsd,
            ResolvedHostAvatar::DistroLogo {
                key: "freebsd",
                logo_path: "distro/freebsd.svg",
                bg_hex: 0xAB2B28,
                uninverted_h3c: false,
            }
        );

        // Compact non-circular corner radii (`xs`: 16px/4px, `tree`: 24px/6px, `lg`: 44px/12px)
        assert_eq!((AvatarSize::Xs.edge_px(), AvatarSize::Xs.radius_px()), (16.0, 4.0));
        assert_eq!((AvatarSize::Tree.edge_px(), AvatarSize::Tree.radius_px()), (24.0, 6.0));
        assert_eq!((AvatarSize::Lg.edge_px(), AvatarSize::Lg.radius_px()), (44.0, 12.0));
    }
}
