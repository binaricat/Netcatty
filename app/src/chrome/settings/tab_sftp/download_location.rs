use super::*;
use crate::chrome::i18n::Messages;
use std::path::PathBuf;

enum DirectoryAction {
    PickerFinished(Option<PathBuf>),
    Reset,
}

impl DirectoryAction {
    #[must_use = "persist the settings when the action commits a directory"]
    fn apply(self, directory: &mut String, selecting: &mut bool) -> bool {
        match self {
            Self::PickerFinished(choice) => {
                *selecting = false;
                let Some(path) = choice else { return false };
                *directory = path.to_string_lossy().into_owned();
            }
            Self::Reset => directory.clear(),
        }
        true
    }
}

fn update_directory(
    view: &mut SettingsWindowView,
    action: DirectoryAction,
    cx: &mut Context<SettingsWindowView>,
) {
    let state = &mut view.state;
    if action.apply(&mut state.sftp_download_dir, &mut state.selecting_download_dir) {
        view.persist_settings(&*cx);
    }
    cx.notify();
}

fn browse(
    view: &mut SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    if view.state.selecting_download_dir {
        return;
    }
    view.state.selecting_download_dir = true;
    cx.notify();
    let title = Messages::current(cx).text("settings.sftp.downloadLocation.select");
    let configured = PathBuf::from(&view.state.sftp_download_dir);
    let directory = if configured.is_absolute() && configured.is_dir() {
        configured
    } else {
        dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_default()
    };
    let picker = if cx.is_test() {
        Some(cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(title.into()),
        }))
    } else {
        None
    };
    let dialog = picker.is_none().then(|| {
        rfd::AsyncFileDialog::new()
            .set_parent(window)
            .set_title(title)
            .set_directory(directory)
    });
    cx.spawn(async move |view, cx| {
        let choice = match (picker, dialog) {
            (Some(picker), _) => picker
                .await
                .ok()
                .and_then(Result::ok)
                .flatten()
                .and_then(|paths| paths.into_iter().next()),
            (_, Some(dialog)) => dialog
                .pick_folder()
                .await
                .map(|entry| entry.path().to_owned()),
            _ => None,
        };
        let _ = view.update(cx, |view, cx| {
            update_directory(view, DirectoryAction::PickerFinished(choice), cx);
        });
    })
    .detach();
}

pub(super) fn section(
    view: &SettingsWindowView,
    m: Messages,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let anchor = "sftp-default-download-directory";
    let focus = view.select_trigger(anchor, cx);
    let configured = !view.state.sftp_download_dir.is_empty();
    let label = if configured {
        view.state.sftp_download_dir.clone()
    } else {
        m.text("settings.sftp.downloadLocation.systemDefault")
            .to_owned()
    };
    let controls = div()
        .w_full()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(
            div()
                .id("sftp-download-directory")
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(14.))
                .rounded_md()
                .border_1()
                .border_color(ui.input)
                .bg(tokens.background)
                .px(px(12.))
                .py(px(8.))
                .when(configured, |el| {
                    el.font_family(crate::theme::MONO_FONT_FAMILY)
                })
                .when(!configured, |el| el.text_color(tokens.muted_foreground))
                .child(label.clone())
                .tooltip(move |window, cx| netcatty_ui::controls::text_tooltip(label.clone()).build(window, cx)),
        )
        .child(
            NcButton::new("sftp-download-dir-browse", &ui)
                .label(m.text("settings.sftp.downloadLocation.browse"))
                .disabled(view.state.selecting_download_dir)
                .track_focus(&focus)
                .variant(NcButtonVariant::Outline)
                .size(NcButtonSize::Sm)
                .on_click(cx.listener(|view, _, window, cx| browse(view, window, cx))),
        )
        .when(configured, |el| {
            let title = m.text("settings.sftp.downloadLocation.reset");
            el.child(
                div()
                    .id("sftp-download-dir-reset-tip")
                    .tooltip(move |window, cx| netcatty_ui::controls::text_tooltip(title).build(window, cx))
                    .child(
                        NcButton::new("sftp-download-dir-reset", &ui)
                            .disabled(view.state.selecting_download_dir)
                            .accessibility_label(title)
                            .variant(NcButtonVariant::Ghost)
                            .size(NcButtonSize::IconSm)
                            .icon(IconName::RotateCcw)
                            .on_click(cx.listener(|view, _, _, cx| {
                                update_directory(view, DirectoryAction::Reset, cx);
                            })),
                    ),
            )
        });
    let row = div()
        .debug_selector(|| "sftp-download-content".into())
        .w_full()
        .flex()
        .flex_col()
        .py(px(12.))
        .child(
            div()
                .text_size(px(14.))
                .line_height(px(20.))
                .font_weight(FontWeight::MEDIUM)
                .child(m.text("settings.sftp.downloadLocation.directory")),
        )
        .child(
            div()
                .mt(px(2.))
                .mb(px(8.))
                .line_height(px(16.))
                .text_size(px(12.))
                .text_color(tokens.muted_foreground)
                .child(m.text("settings.sftp.downloadLocation.directoryDesc")),
        )
        .child(controls);
    let section = section_block(
        &tokens,
        m.text("settings.sftp.downloadLocation"),
        setting_card(&tokens, vec![row.into_any_element()]),
    );
    super::super::keyboard::settings_anchor(section.id(anchor), anchor, focus, view, &tokens, cx)
}

#[cfg(test)]
mod tests {
    use super::DirectoryAction::{PickerFinished, Reset};

    #[test]
    fn download_directory_choice_cancel_and_reset() {
        let mut directory = String::from("previous");
        let mut selecting = true;
        assert!(!PickerFinished(None).apply(&mut directory, &mut selecting));
        assert!(!selecting);
        assert_eq!(directory, "previous");

        // Re-selecting the same directory still commits the choice.
        for _ in 0..2 {
            selecting = true;
            let choice = PickerFinished(Some("下载 folder".into()));
            assert!(choice.apply(&mut directory, &mut selecting));
            assert!(!selecting);
            assert_eq!(directory, "下载 folder");
        }

        assert!(Reset.apply(&mut directory, &mut selecting));
        assert!(directory.is_empty());
        assert!(!selecting);
    }
}
