use super::*;
use netcatty_domain::models::WebDavAuthType;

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
        "webdav" => {
            let auth = view.state.storage_draft.auth.unwrap_or(p.creds.webdav_auth);
            let token = UiInputRegistry::ensure_masked(
                "settings.sync.webdav.token", &p.creds.webdav_token, messages.text("cloudSync.webdav.token"), window, cx,
            );
            let url = UiInputRegistry::ensure(
                "settings.sync.webdav.url",
                &p.creds.webdav_url,
                "https://cloud.example.com/remote.php/dav/files/user",
                window,
                &mut *cx,
            );
            let user = UiInputRegistry::ensure(
                "settings.sync.webdav.username",
                &p.creds.webdav_username,
                messages.text("cloudSync.webdav.username"),
                window,
                &mut *cx,
            );
            let pass = UiInputRegistry::ensure_masked(
                "settings.sync.webdav.password",
                &p.creds.webdav_password,
                messages.text("cloudSync.webdav.password"),
                window,
                &mut *cx,
            );
            let path = UiInputRegistry::ensure(
                "settings.sync.webdav.path",
                &p.creds.webdav_path,
                "/netcatty-vault.json",
                window,
                &mut *cx,
            );
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    NcField::new(messages.text("cloudSync.webdav.endpoint"), ui)
                        .required(true)
                        .control(
                            NcInput::new(&url, ui)
                                .size(NcInputSize::Sm)
                                .monospace(true),
                        ),
                )
                .child(NcField::new(messages.text("cloudSync.webdav.authType"), ui).control(
                    super::super::sections::render_select_dropdown(
                        "sync-webdav-auth", view, tokens,
                        match auth {
                            WebDavAuthType::Basic => "basic",
                            WebDavAuthType::Digest => "digest",
                            WebDavAuthType::Token => "token",
                        },
                        &[
                            ("basic", messages.text("cloudSync.webdav.auth.basic")),
                            ("digest", messages.text("cloudSync.webdav.auth.digest")),
                            ("token", messages.text("cloudSync.webdav.auth.token")),
                        ],
                        150.0,
                        move |settings, selected, _, _| {
                            if settings.state.sync_providers[idx].busy { return; }
                            settings.state.storage_draft.auth = Some(match selected.as_ref() {
                                "digest" => WebDavAuthType::Digest,
                                "token" => WebDavAuthType::Token,
                                "basic" => WebDavAuthType::Basic,
                                _ => return,
                            });
                        }, cx,
                    )
                ))
                .when(auth == WebDavAuthType::Token, |fields| fields.child(
                    NcField::new(messages.text("cloudSync.webdav.token"), ui).required(true).control(
                        NcInput::new(&token, ui).size(NcInputSize::Sm).mask_toggle(true)
                    )
                ))
                .when(auth != WebDavAuthType::Token, |fields| fields.child(
                    div()
                        .w_full()
                        .grid()
                        .grid_cols(2)
                        .gap(px(10.0))
                        .child(
                            NcField::new(messages.text("cloudSync.webdav.username"), ui).required(true)
                                .control(NcInput::new(&user, ui).size(NcInputSize::Sm)),
                        )
                        .child(
                            NcField::new(messages.text("cloudSync.webdav.password"), ui).required(true).control(
                                NcInput::new(&pass, ui)
                                    .size(NcInputSize::Sm)
                                    .mask_toggle(true),
                            ),
                        ),
                ))
                .child(
                    NcField::new(messages.text("cloudSync.provider.path"), ui).control(
                        NcInput::new(&path, ui)
                            .size(NcInputSize::Sm)
                            .monospace(true),
                    ),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .pt(px(2.0))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(tokens.muted_foreground)
                                .child(messages.text("cloudSync.webdav.allowInsecure")),
                        )
                        .child(render_toggle(
                            "sync-webdav-allow-insecure",
                            tokens,
                            view.state.storage_draft.webdav_insecure.unwrap_or(p.creds.webdav_allow_insecure),
                            move |this, _, _| {
                                if let Some(item) = this.state.sync_providers.get(idx).filter(|p| !p.busy) {
                                    let draft = &mut this.state.storage_draft.webdav_insecure;
                                    *draft = Some(!draft.unwrap_or(item.creds.webdav_allow_insecure));
                                }
                            },
                            cx,
                        )),
                )
                .into_any_element()
        }
        "s3" => {
            let endpoint = UiInputRegistry::ensure(
                "settings.sync.s3.endpoint",
                &p.creds.s3_endpoint,
                "https://s3.us-east-1.amazonaws.com",
                window,
                &mut *cx,
            );
            let bucket = UiInputRegistry::ensure(
                "settings.sync.s3.bucket",
                &p.creds.s3_bucket,
                "my-netcatty-vault",
                window,
                &mut *cx,
            );
            let region = UiInputRegistry::ensure(
                "settings.sync.s3.region",
                &p.creds.s3_region,
                "us-east-1",
                window,
                &mut *cx,
            );
            let access = UiInputRegistry::ensure(
                "settings.sync.s3.access_key",
                &p.creds.s3_access_key,
                "AKIA...",
                window,
                &mut *cx,
            );
            let secret = UiInputRegistry::ensure_masked(
                "settings.sync.s3.secret_key",
                &p.creds.s3_secret_key,
                messages.text("cloudSync.s3.secretAccessKey"),
                window,
                &mut *cx,
            );
            let session_token = UiInputRegistry::ensure_masked(
                "settings.sync.s3.session_token", &p.creds.s3_session_token,
                messages.text("cloudSync.s3.sessionToken"), window, cx,
            );
            let prefix = UiInputRegistry::ensure(
                "settings.sync.s3.prefix", p.creds.s3_prefix.as_deref().unwrap_or_default(), "", window, cx,
            );
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    NcField::new(messages.text("cloudSync.s3.endpoint"), ui)
                        .required(true)
                        .control(
                            NcInput::new(&endpoint, ui)
                                .size(NcInputSize::Sm)
                                .monospace(true),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .grid()
                        .grid_cols(2)
                        .gap(px(10.0))
                        .child(
                            NcField::new(messages.text("cloudSync.s3.bucket"), ui).required(true).control(
                                NcInput::new(&bucket, ui)
                                    .size(NcInputSize::Sm)
                                    .monospace(true),
                            ),
                        )
                        .child(
                            NcField::new(messages.text("cloudSync.s3.region"), ui).required(true).control(
                                NcInput::new(&region, ui)
                                    .size(NcInputSize::Sm)
                                    .monospace(true),
                            ),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .grid()
                        .grid_cols(2)
                        .gap(px(10.0))
                        .child(
                            NcField::new(messages.text("cloudSync.s3.accessKeyId"), ui).required(true).control(
                                NcInput::new(&access, ui)
                                    .size(NcInputSize::Sm)
                                    .monospace(true),
                            ),
                        )
                        .child(
                            NcField::new(messages.text("cloudSync.s3.secretAccessKey"), ui).required(true).control(
                                NcInput::new(&secret, ui)
                                    .size(NcInputSize::Sm)
                                    .monospace(true)
                                    .mask_toggle(true),
                            ),
                        ),
                )
                .child(NcField::new(messages.text("cloudSync.s3.sessionToken"), ui).control(
                    NcInput::new(&session_token, ui).size(NcInputSize::Sm).mask_toggle(true),
                ))
                .child(NcField::new(messages.text("cloudSync.s3.prefix"), ui).control(
                    NcInput::new(&prefix, ui).size(NcInputSize::Sm).monospace(true),
                ))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div().flex_1().min_w_0()
                                .text_size(px(12.0))
                                .text_color(tokens.muted_foreground)
                                .child(messages.text("cloudSync.s3.forcePathStyle")),
                        )
                        .child(render_toggle(
                            "sync-s3-path-style",
                            tokens,
                            view.state.storage_draft.path_style.unwrap_or(p.creds.s3_force_path_style),
                            move |this, _, _| {
                                if let Some(item) = this.state.sync_providers.get(idx).filter(|p| !p.busy) {
                                    let draft = &mut this.state.storage_draft.path_style;
                                    *draft = Some(!draft.unwrap_or(item.creds.s3_force_path_style));
                                }
                            },
                            cx,
                        )),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .pt(px(2.0))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(tokens.muted_foreground)
                                .child(messages.text("cloudSync.s3.allowInsecure")),
                        )
                        .child(render_toggle(
                            "sync-s3-allow-insecure",
                            tokens,
                            view.state.storage_draft.s3_insecure.unwrap_or(p.creds.s3_allow_insecure),
                            move |this, _, _| {
                                if let Some(item) = this.state.sync_providers.get(idx).filter(|p| !p.busy) {
                                    let draft = &mut this.state.storage_draft.s3_insecure;
                                    *draft = Some(!draft.unwrap_or(item.creds.s3_allow_insecure));
                                }
                            },
                            cx,
                        )),
                )
                .into_any_element()
        }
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

