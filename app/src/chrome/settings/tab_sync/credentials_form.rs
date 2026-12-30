use super::*;

pub(super) fn render_provider_credential_fields(
    view: &SettingsWindowView,
    p: &CloudProviderState,
    idx: usize,
    tokens: &crate::theme::NetcattyTokens,
    ui: &UiTokens,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let messages = netcatty_ui::i18n::Messages::current(cx);
    match p.id.as_str() {
        "github" => {
            let tok = UiInputRegistry::ensure_masked(
                "settings.sync.github.token",
                &p.creds.github_token,
                messages.text("cloudSync.provider.gistScope"),
                window,
                &mut *cx,
            );
            let gist_id = UiInputRegistry::ensure(
                "settings.sync.github.gist_id",
                &p.creds.github_gist_id,
                messages.text("cloudSync.provider.gistHint"),
                window,
                &mut *cx,
            );
            let filename = UiInputRegistry::ensure(
                "settings.sync.github.filename",
                &p.creds.github_filename,
                "netcatty-vault.json",
                window,
                &mut *cx,
            );
            let api_base = UiInputRegistry::ensure(
                "settings.sync.github.api_base",
                &p.creds.github_api_base,
                "https://api.github.com",
                window,
                &mut *cx,
            );
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    NcField::new(messages.text("cloudSync.provider.personalToken"), ui)
                        .required(true)
                        .control(
                            NcInput::new(&tok, ui)
                                .size(NcInputSize::Sm)
                                .monospace(true)
                                .mask_toggle(true),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .grid()
                        .grid_cols(2)
                        .gap(px(10.0))
                        .child(
                            NcField::new(messages.text("cloudSync.provider.gistId"), ui).control(
                                NcInput::new(&gist_id, ui)
                                    .size(NcInputSize::Sm)
                                    .monospace(true),
                            ),
                        )
                        .child(
                            NcField::new(messages.text("cloudSync.provider.snapshotFile"), ui).control(
                                NcInput::new(&filename, ui)
                                    .size(NcInputSize::Sm)
                                    .monospace(true),
                            ),
                        ),
                )
                .child(
                    NcField::new(messages.text("cloudSync.provider.apiBase"), ui).control(
                        NcInput::new(&api_base, ui)
                            .size(NcInputSize::Sm)
                            .monospace(true),
                    ),
                )
                .into_any_element()
        }
        "webdav" | "s3" => storage_form::fields(view, p, idx, tokens, ui, window, cx),
        "google" => {
            let tok = UiInputRegistry::ensure_masked(
                "settings.sync.google.token",
                &p.creds.google_access_token,
                messages.text("cloudSync.provider.accessToken"),
                window,
                &mut *cx,
            );
            let file_id = UiInputRegistry::ensure(
                "settings.sync.google.file_id",
                &p.creds.google_file_id,
                messages.text("cloudSync.provider.fileId"),
                window,
                &mut *cx,
            );
            let filename = UiInputRegistry::ensure(
                "settings.sync.google.filename",
                &p.creds.google_folder_or_file,
                "netcatty-vault.json",
                window,
                &mut *cx,
            );
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    NcField::new(messages.text("cloudSync.provider.accessToken"), ui)
                        .required(true)
                        .control(
                            NcInput::new(&tok, ui)
                                .size(NcInputSize::Sm)
                                .monospace(true)
                                .mask_toggle(true),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .grid()
                        .grid_cols(2)
                        .gap(px(10.0))
                        .child(
                            NcField::new(messages.text("cloudSync.provider.fileId"), ui).control(
                                NcInput::new(&file_id, ui)
                                    .size(NcInputSize::Sm)
                                    .monospace(true),
                            ),
                        )
                        .child(
                            NcField::new(messages.text("cloudSync.provider.appFile"), ui).control(
                                NcInput::new(&filename, ui)
                                    .size(NcInputSize::Sm)
                                    .monospace(true),
                            ),
                        ),
                )
                .into_any_element()
        }
        _ => {
            let tok = UiInputRegistry::ensure_masked(
                "settings.sync.onedrive.token",
                &p.creds.onedrive_access_token,
                messages.text("cloudSync.provider.accessToken"),
                window,
                &mut *cx,
            );
            let filename = UiInputRegistry::ensure(
                "settings.sync.onedrive.filename",
                &p.creds.onedrive_folder_or_file,
                "netcatty-vault.json",
                window,
                &mut *cx,
            );
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    NcField::new(messages.text("cloudSync.provider.accessToken"), ui)
                        .required(true)
                        .control(
                            NcInput::new(&tok, ui)
                                .size(NcInputSize::Sm)
                                .monospace(true)
                                .mask_toggle(true),
                        ),
                )
                .child(
                    NcField::new(messages.text("cloudSync.provider.appFile"), ui).control(
                        NcInput::new(&filename, ui)
                            .size(NcInputSize::Sm)
                            .monospace(true),
                    ),
                )
                .into_any_element()
        }
    }
}

