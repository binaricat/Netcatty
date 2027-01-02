use super::*;
use netcatty_domain::models::WebDavAuthType;

// Only controls without an InputState need a separate draft. An abandoned
// configuration must not change how the saved account authenticates.
#[derive(Default)]
pub(in crate::chrome::settings) struct StorageDraft {
    pub(super) auth: Option<WebDavAuthType>,
    pub(super) show_secret: bool,
    pub(super) webdav_insecure: Option<bool>,
    pub(super) s3_insecure: Option<bool>,
    s3_target_changed: bool,
    pub(super) path_style: Option<bool>,
}

impl StorageDraft {
    fn change_s3_target(&mut self, owner: gpui_kit::WindowId, cx: &mut App) {
        self.s3_target_changed = true;
        self.s3_insecure = Some(false);
        self.show_secret = false;
        UiInputRegistry::remove_inputs(owner, [
            "settings.sync.s3.access_key".into(),
            "settings.sync.s3.secret_key".into(),
            "settings.sync.s3.session_token".into(),
        ], cx);
    }

    pub(super) fn apply(&self, id: &str, creds: &mut SyncProviderCredentials) {
        match id {
            "webdav" => {
                creds.webdav_auth = self.auth.unwrap_or(creds.webdav_auth);
                creds.webdav_allow_insecure =
                    self.webdav_insecure.unwrap_or(creds.webdav_allow_insecure);
            }
            "s3" => {
                if self.s3_target_changed {
                    creds.s3_access_key.clear();
                    creds.s3_secret_key.clear();
                    creds.s3_session_token.clear();
                }
                creds.s3_allow_insecure = self.s3_insecure.unwrap_or(creds.s3_allow_insecure);
                creds.s3_force_path_style = self.path_style.unwrap_or(creds.s3_force_path_style);
            }
            _ => {}
        }
    }
}

pub(super) fn fields(
    view: &SettingsWindowView,
    p: &CloudProviderState,
    idx: usize,
    tokens: &crate::theme::NetcattyTokens,
    ui: &UiTokens,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let labels = netcatty_ui::i18n::Messages::current(cx);
    let draft = &view.state.storage_draft;
    let creds = &p.creds;
    let owner = cx.weak_entity();
    let connected = p.connected;
    let checkbox =
        |id: &'static str, label: &'static str, checked: bool, set: fn(&mut StorageDraft, bool)| {
            let entity = owner.clone();
            NcCheckbox::new(id, checked, ui)
                .label(labels.text(label))
                .disabled(p.busy)
                .on_change(move |value, _, cx| {
                    let _ = entity.update(cx, |v, cx| {
                        if connected && id == "sync-s3-path-style" {
                            v.state.storage_draft.change_s3_target(v.input_owner, cx);
                        }
                        set(&mut v.state.storage_draft, value);
                        cx.notify();
                    });
                })
        };
    let webdav = p.id == "webdav";
    let weak = cx.weak_entity();
    let show = NcCheckbox::new("sync-show-secret", draft.show_secret, ui)
        .label(labels.text(if webdav {
            "cloudSync.webdav.showSecret"
        } else {
            "cloudSync.s3.showSecret"
        }))
        .on_change(move |show, window, cx| {
            let _ = weak.update(cx, |v, cx| {
                v.state.storage_draft.show_secret = show;
                let fields = if webdav {
                    [
                        "settings.sync.webdav.password",
                        "settings.sync.webdav.token",
                    ]
                } else {
                    [
                        "settings.sync.s3.secret_key",
                        "settings.sync.s3.session_token",
                    ]
                };
                for key in fields {
                    UiInputRegistry::set_masked(key, !show, window, cx);
                }
                cx.notify();
            });
        });
    let form = div().w_full().flex().flex_col().gap(px(12.));
    if webdav {
        let url = UiInputRegistry::ensure(
            "settings.sync.webdav.url",
            &creds.webdav_url,
            "https://dav.example.com/remote.php/webdav/",
            window,
            cx,
        );
        let user = UiInputRegistry::ensure(
            "settings.sync.webdav.username",
            &creds.webdav_username,
            "",
            window,
            cx,
        );
        for key in ["settings.sync.webdav.url", "settings.sync.webdav.username"] {
            if !connected && key == "settings.sync.webdav.username" {
                continue;
            }
            let entity = owner.clone();
            UiInputRegistry::on_input_change(key, window, cx, move |_, cx| {
                let _ = entity.update(cx, |v, cx| {
                    if connected {
                        v.state.storage_draft.webdav_insecure = Some(false);
                    }
                    cx.notify();
                });
            });
        }
        let manual_only = url::Url::parse(url.read(cx).value().trim())
            .is_ok_and(|url| netcatty_domain::storage::DesktopSync::webdav_http_blocks_restore(&url));
        let pass = UiInputRegistry::ensure_masked(
            "settings.sync.webdav.password",
            "",
            if creds.webdav_password.is_empty() { "" } else { "••••••••" },
            window,
            cx,
        );
        let token = UiInputRegistry::ensure_masked(
            "settings.sync.webdav.token",
            "",
            if creds.webdav_token.is_empty() { "" } else { "••••••••" },
            window,
            cx,
        );
        let auth = draft.auth.unwrap_or(creds.webdav_auth);
        let select = super::super::sections::render_select_dropdown(
            "sync-webdav-auth",
            view,
            tokens,
            match auth {
                WebDavAuthType::Basic => "basic",
                WebDavAuthType::Digest => "digest",
                WebDavAuthType::Token => "token",
            },
            &[
                ("basic", labels.text("cloudSync.webdav.auth.basic")),
                ("digest", labels.text("cloudSync.webdav.auth.digest")),
                ("token", labels.text("cloudSync.webdav.auth.token")),
            ],
            150.,
            move |settings, selected, _, _| {
                if settings.state.sync_providers[idx].busy {
                    return;
                }
                if connected {
                    settings.state.storage_draft.webdav_insecure = Some(false);
                }
                settings.state.storage_draft.auth = Some(match selected.as_ref() {
                    "digest" => WebDavAuthType::Digest,
                    "token" => WebDavAuthType::Token,
                    "basic" => WebDavAuthType::Basic,
                    _ => return,
                });
            },
            cx,
        );
        let mut form = form
            .when(manual_only, |form| form.gap(px(8.)))
            .child(gate_field(
                labels.text("cloudSync.webdav.endpoint"),
                ui,
                NcInput::new(&url, ui),
            ))
            .when(manual_only, |form| {
                form.child(
                    div()
                        .debug_selector(|| "sync-webdav-http-notice".into())
                        .text_size(px(13.))
                        .line_height(px(18.))
                        .text_color(tokens.foreground)
                        .child(labels.text("cloudSync.webdav.restoreHttps")),
                )
            })
            .child(gate_field(
                labels.text("cloudSync.webdav.authType"),
                ui,
                select,
            ));
        if auth == WebDavAuthType::Token {
            form = form.child(gate_field(
                labels.text("cloudSync.webdav.token"),
                ui,
                NcInput::new(&token, ui),
            ));
        } else {
            form = form
                .child(gate_field(
                    labels.text("cloudSync.webdav.username"),
                    ui,
                    NcInput::new(&user, ui),
                ))
                .child(gate_field(
                    labels.text("cloudSync.webdav.password"),
                    ui,
                    NcInput::new(&pass, ui),
                ));
        }
        // Electron uses the default file. Preserve editable paths for existing custom accounts.
        if !matches!(
            creds.webdav_path.as_str(),
            "" | "/netcatty-vault.json" | "netcatty-vault.json"
        ) {
            let path = UiInputRegistry::ensure(
                "settings.sync.webdav.path",
                &creds.webdav_path,
                "",
                window,
                cx,
            );
            form = form.child(gate_field(
                labels.text("cloudSync.provider.path"),
                ui,
                NcInput::new(&path, ui),
            ));
        }
        return form
            .child(show)
            .child(checkbox(
                "sync-webdav-allow-insecure",
                "cloudSync.webdav.allowInsecure",
                draft.webdav_insecure.unwrap_or(creds.webdav_allow_insecure),
                |d, value| d.webdav_insecure = Some(value),
            ))
            .into_any_element();
    }

    let endpoint = UiInputRegistry::ensure(
        "settings.sync.s3.endpoint",
        &creds.s3_endpoint,
        "https://s3.example.com",
        window,
        cx,
    );
    let region = UiInputRegistry::ensure(
        "settings.sync.s3.region",
        &creds.s3_region,
        "us-east-1",
        window,
        cx,
    );
    let bucket = UiInputRegistry::ensure(
        "settings.sync.s3.bucket",
        &creds.s3_bucket,
        "netcatty-backups",
        window,
        cx,
    );
    // Virtual-host addressing makes the bucket part of the host. Never carry
    // saved credentials or a certificate exception to an edited destination.
    if connected {
        for key in ["settings.sync.s3.endpoint", "settings.sync.s3.bucket"] {
            let entity = owner.clone();
            UiInputRegistry::on_input_change(key, window, cx, move |_, cx| {
                let _ = entity.update(cx, |v, cx| {
                    v.state.storage_draft.change_s3_target(v.input_owner, cx);
                    cx.notify();
                });
            });
        }
    }
    let access = UiInputRegistry::ensure(
        "settings.sync.s3.access_key",
        if draft.s3_target_changed { "" } else { &creds.s3_access_key },
        "",
        window,
        cx,
    );
    let secret = UiInputRegistry::ensure_masked(
        "settings.sync.s3.secret_key",
        if draft.s3_target_changed { "" } else { &creds.s3_secret_key },
        "",
        window,
        cx,
    );
    let session = UiInputRegistry::ensure_masked(
        "settings.sync.s3.session_token",
        if draft.s3_target_changed { "" } else { &creds.s3_session_token },
        "",
        window,
        cx,
    );
    let prefix = UiInputRegistry::ensure(
        "settings.sync.s3.prefix",
        creds.s3_prefix.as_deref().unwrap_or_default(),
        "backups/netcatty",
        window,
        cx,
    );
    form.child(gate_field(
        labels.text("cloudSync.s3.endpoint"),
        ui,
        NcInput::new(&endpoint, ui),
    ))
    .child(
        div()
            .w_full()
            .grid()
            .grid_cols(2)
            .gap(px(12.))
            .child(gate_field(
                labels.text("cloudSync.s3.region"),
                ui,
                NcInput::new(&region, ui),
            ))
            .child(gate_field(
                labels.text("cloudSync.s3.bucket"),
                ui,
                NcInput::new(&bucket, ui),
            )),
    )
    .child(gate_field(
        labels.text("cloudSync.s3.accessKeyId"),
        ui,
        NcInput::new(&access, ui),
    ))
    .child(gate_field(
        labels.text("cloudSync.s3.secretAccessKey"),
        ui,
        NcInput::new(&secret, ui),
    ))
    .child(gate_field(
        labels.text("cloudSync.s3.sessionToken"),
        ui,
        NcInput::new(&session, ui),
    ))
    .child(gate_field(
        labels.text("cloudSync.s3.prefix"),
        ui,
        NcInput::new(&prefix, ui),
    ))
    .child(checkbox(
        "sync-s3-path-style",
        "cloudSync.s3.forcePathStyle",
        draft.path_style.unwrap_or(creds.s3_force_path_style),
        |d, value| d.path_style = Some(value),
    ))
    .child(checkbox(
        "sync-s3-allow-insecure",
        "cloudSync.s3.allowInsecure",
        draft.s3_insecure.unwrap_or(creds.s3_allow_insecure),
        |d, value| d.s3_insecure = Some(value),
    ))
    .child(show)
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn storage_auth_required_fields_and_draft_isolation() {
        let saved = SyncProviderCredentials {
            webdav_url: "https://example.invalid/dav".into(),
            webdav_username: "user".into(),
            ..Default::default()
        };
        let mut creds = saved.clone();
        assert!(build_sync_provider_config("webdav", &creds).is_err());
        StorageDraft {
            auth: Some(WebDavAuthType::Digest),
            webdav_insecure: Some(true),
            ..Default::default()
        }
        .apply("webdav", &mut creds);
        assert_eq!(saved.webdav_auth, WebDavAuthType::Basic);
        assert!(!saved.webdav_allow_insecure);
        assert!(build_sync_provider_config("webdav", &creds).is_err());
        creds.webdav_password = " secret ".into();
        assert!(matches!(
            build_sync_provider_config("webdav", &creds),
            Ok(crate::runtime::sync_runtime::SyncProviderConfig::WebDav {
                digest: true,
                allow_insecure: true,
                token: None,
                ..
            })
        ));
        creds.webdav_auth = WebDavAuthType::Token;
        assert!(build_sync_provider_config("webdav", &creds).is_err());
        creds.webdav_token = "token".into();
        assert!(matches!(
            build_sync_provider_config("webdav", &creds),
            Ok(crate::runtime::sync_runtime::SyncProviderConfig::WebDav {
                digest: false,
                username: None,
                password: None,
                ..
            })
        ));
        creds.s3_endpoint = "example.invalid".into();
        creds.s3_access_key = "id".into();
        creds.s3_secret_key = "secret".into();
        creds.s3_bucket = "test".into();
        assert!(build_sync_provider_config("s3", &creds).is_err());
        creds.s3_region = "region".into();
        assert!(build_sync_provider_config("s3", &creds).is_ok());
    }
}
