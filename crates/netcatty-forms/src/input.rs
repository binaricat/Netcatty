#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NcInputSize {
    /// `h-10` (40px) — official shadcn default input height.
    #[default]
    Default,
    /// Borderless search shared by all Vault pages.
    VaultSearch,
    /// `h-9` (36px) — HostDetails / form row input height.
    Sm,
    /// `h-8` (32px) — compact search bars and toolbar fields.
    Compact,
    /// `h-7` (28px) — System panel `SystemPanelSearch` toolbar field.
    Toolbar,
    /// `h-6` (24px) — inline SFTP filter.
    Inline,
    /// Electron host form text field (40px), or centered port field (32px).
    HostField,
    HostPort,
    /// Small terminal-palette hex values (10px text + 2px vertical padding and border).
    Xs,
}

impl NcInputSize {
    pub const fn height_px(self) -> f32 {
        match self {
            Self::Default | Self::VaultSearch | Self::HostField => 40.0,
            Self::Sm => 36.0,
            Self::Compact | Self::HostPort => 32.0,
            Self::Toolbar => 28.0,
            Self::Inline => 24.0,
            Self::Xs => 21.0,
        }
    }

    pub const fn font_size_px(self) -> f32 {
        match self {
            Self::VaultSearch | Self::HostField | Self::HostPort => 14.0,
            Self::Default | Self::Sm => 13.0,
            Self::Compact | Self::Inline | Self::Toolbar => 12.0,
            Self::Xs => 10.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::NcInputSize;

    #[test]
    fn input_sizes_match_official_heights() {
        assert_eq!(NcInputSize::Default.height_px(), 40.0);
        assert_eq!(NcInputSize::Sm.height_px(), 36.0);
        assert_eq!(NcInputSize::Compact.height_px(), 32.0);
        assert_eq!(NcInputSize::Toolbar.height_px(), 28.0);
    }

    #[test]
    fn input_font_sizes_scale_by_density() {
        assert_eq!(NcInputSize::Default.font_size_px(), 13.0);
        assert_eq!(NcInputSize::Sm.font_size_px(), 13.0);
        assert_eq!(NcInputSize::Compact.font_size_px(), 12.0);
        assert_eq!(NcInputSize::Toolbar.font_size_px(), 12.0);
    }
}
