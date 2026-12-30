use super::*;

#[cfg(test)]
mod tests {
    use super::{
        renderer_to_domain_theme, CustomThemeModalState, ThemeColorField, ThemeCustomizeModalState,
    };
    use netcatty_domain::appearance::{DEFAULT_FONT_SIZE, MAX_FONT_SIZE, MIN_FONT_SIZE};
    use netcatty_terminal::themes::all_themes;

    #[test]
    fn custom_theme_editor_intense_foreground_toggle_preserves_palette() {
        let mut base = renderer_to_domain_theme(&all_themes()[0]);
        base.colors.foreground_intense = None;
        let original_palette = base.colors.clone();

        let mut modal = CustomThemeModalState::open_edit(&base);
        assert!(modal.editing_theme.colors.foreground_intense.is_none());

        // Enable switch -> initializes to foreground color.
        modal.set_foreground_intense_enabled(true);
        assert_eq!(
            modal.editing_theme.colors.foreground_intense.as_deref(),
            Some(modal.editing_theme.colors.foreground.as_str())
        );

        // Edit to #ff8800 (and verify #rgb expansion too).
        assert!(modal.set_color(ThemeColorField::ForegroundIntense, "#f80"));
        assert_eq!(
            modal.editing_theme.colors.foreground_intense.as_deref(),
            Some("#ff8800")
        );

        // Disable switch -> removes foregroundIntense without changing any other palette field.
        modal.set_foreground_intense_enabled(false);
        assert_eq!(modal.editing_theme.colors.foreground_intense, None);
        assert_eq!(modal.editing_theme.colors, original_palette);
    }

    #[test]
    fn theme_customize_modal_cancel_reverts_and_escape_closes_child_first() {
        let base = renderer_to_domain_theme(&all_themes()[0]);
        let mut state = ThemeCustomizeModalState::open_with(
            Some("netcatty-dark".into()),
            Some("netcatty-dark".into()),
            "menlo".into(),
            DEFAULT_FONT_SIZE,
            vec![],
        );

        state.select_theme("dracula");
        assert_eq!(state.step_font_size(2.0), 16.0);
        assert_eq!(state.step_font_size(100.0), MAX_FONT_SIZE);
        assert_eq!(state.step_font_size(-100.0), MIN_FONT_SIZE);

        // Open child editor; first Esc closes child only, parent remains open.
        state.child_editor = Some(CustomThemeModalState::open_new_from_base(&base, 1234));
        assert!(state.handle_escape().is_none());
        assert!(state.open);
        assert!(state.child_editor.is_none());

        // Second Esc closes parent and reverts to original values.
        let revert = state.handle_escape().expect("parent should cancel");
        assert!(!state.open);
        assert_eq!(revert.theme_id.as_deref(), Some("netcatty-dark"));
        assert_eq!(revert.font_id, "menlo");
        assert_eq!(revert.font_size, DEFAULT_FONT_SIZE);
    }

    #[test]
    fn custom_theme_escape_respects_the_application_lock() {
        let base = renderer_to_domain_theme(&all_themes()[0]);
        let mut modal = CustomThemeModalState::open_edit(&base);


        // App Lock blocks Escape dismiss; unlocked allows Escape dismiss.
        assert!(!modal.handle_escape(true));
        assert!(modal.open);
        assert!(modal.handle_escape(false));
        assert!(!modal.open);
    }

    #[test]
    fn theme_customize_modal_itermcolors_import_and_delete_fallback() {
        let mut state = ThemeCustomizeModalState::open_with(
            None,
            Some("dracula".into()),
            "menlo".into(),
            DEFAULT_FONT_SIZE,
            vec![],
        );
        let xml = "<plist><dict><key>Background Color</key><dict><key>Red Component</key><real>0</real><key>Green Component</key><real>0</real><key>Blue Component</key><real>0</real></dict><key>Foreground Color</key><dict><key>Red Component</key><real>1</real><key>Green Component</key><real>1</real><key>Blue Component</key><real>1</real></dict></dict></plist>";
        let imported_id = state
            .import_itermcolors_xml(xml, "CustomImport")
            .expect("import succeeds");
        assert_eq!(state.selected_theme_id, imported_id);
        assert_eq!(state.active_tab, super::ThemeCustomizeTab::Theme);
        assert_eq!(state.draft_custom_themes.len(), 1);

        // Deleting currently selected draft falls back to display_theme_id with reset flag.
        let (fallback, should_reset) = state.delete_draft_theme(&imported_id);
        assert_eq!(fallback.as_deref(), Some("dracula"));
        assert!(should_reset);
        assert!(state.draft_custom_themes.is_empty());
    }
}
