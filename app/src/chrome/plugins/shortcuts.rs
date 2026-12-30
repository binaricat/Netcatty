//! Shared workbench shortcut matcher for plugin host surfaces (`shortcuts.ts`).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginWorkbenchShortcut {
    ModK,
    ModS,
    ModT,
    ModW,
    ModZ,
    ModShiftZ,
    Escape,
}

impl PluginWorkbenchShortcut {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ModK => "mod+k",
            Self::ModS => "mod+s",
            Self::ModT => "mod+t",
            Self::ModW => "mod+w",
            Self::ModZ => "mod+z",
            Self::ModShiftZ => "mod+shift+z",
            Self::Escape => "escape",
        }
    }
}

/// Official `matchWorkbenchShortcut` (`shortcuts.ts:15-36`).
pub fn match_workbench_shortcut(
    key: &str,
    meta: bool,
    ctrl: bool,
    alt: bool,
    shift: bool,
    include_undo_redo: bool,
) -> Option<PluginWorkbenchShortcut> {
    if key.eq_ignore_ascii_case("escape") && !meta && !ctrl && !alt {
        return Some(PluginWorkbenchShortcut::Escape);
    }
    let is_mod = meta || ctrl;
    if !is_mod || alt {
        return None;
    }
    match key.to_ascii_lowercase().as_str() {
        "k" if !shift => Some(PluginWorkbenchShortcut::ModK),
        "s" if !shift => Some(PluginWorkbenchShortcut::ModS),
        "t" if !shift => Some(PluginWorkbenchShortcut::ModT),
        "w" if !shift => Some(PluginWorkbenchShortcut::ModW),
        "z" if include_undo_redo && shift => Some(PluginWorkbenchShortcut::ModShiftZ),
        "z" if include_undo_redo && !shift => Some(PluginWorkbenchShortcut::ModZ),
        "y" if include_undo_redo && ctrl && !meta && !shift => {
            Some(PluginWorkbenchShortcut::ModShiftZ)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn matches_expected_workbench_shortcuts() {
        assert_eq!(
            match_workbench_shortcut("k", true, false, false, false, true),
            Some(PluginWorkbenchShortcut::ModK)
        );
        assert_eq!(
            match_workbench_shortcut("K", false, true, false, false, true),
            Some(PluginWorkbenchShortcut::ModK)
        );
        assert_eq!(
            match_workbench_shortcut("s", true, false, false, false, true),
            Some(PluginWorkbenchShortcut::ModS)
        );
        assert_eq!(
            match_workbench_shortcut("z", true, false, false, true, true),
            Some(PluginWorkbenchShortcut::ModShiftZ)
        );
        assert_eq!(
            match_workbench_shortcut("y", false, true, false, false, true),
            Some(PluginWorkbenchShortcut::ModShiftZ)
        );
        assert_eq!(
            match_workbench_shortcut("Escape", false, false, false, false, true),
            Some(PluginWorkbenchShortcut::Escape)
        );
        assert_eq!(
            match_workbench_shortcut("z", true, false, false, false, false),
            None
        );
        assert_eq!(
            match_workbench_shortcut("c", true, false, false, false, true),
            None
        );
    }
}
