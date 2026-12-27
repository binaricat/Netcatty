use super::*;

#[cfg(test)]
mod tests {
    use super::{builtin_panel_themes, ThemePanelTab, ThemePanelUiState};

    #[test]
    fn theme_side_panel_exposes_real_catalog_with_zero_fixtures() {
        assert_eq!(builtin_panel_themes(false).len(), 184);
        assert_eq!(builtin_panel_themes(true).len(), 124);
    }

    #[test]
    fn theme_side_panel_follow_app_hides_custom_tab_and_dropdowns_toggle() {
        let mut state = ThemePanelUiState::default();
        state.active_tab = ThemePanelTab::Custom;
        state.reconcile_follow_app(true);
        assert_eq!(state.active_tab, ThemePanelTab::Theme);

        // Toggle semantics: second click closes dropdown; Esc/outside-click closes too.
        state.toggle_font_weight_menu();
        assert!(state.font_weight_menu_open);
        state.toggle_font_weight_menu();
        assert!(!state.font_weight_menu_open);

        state.toggle_font_weight_menu();
        assert!(state.close_popovers_or_modals());
        assert!(!state.font_weight_menu_open);
    }
}
