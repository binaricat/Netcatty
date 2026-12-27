//! Two-step GitHub plugin install review dialog matching Electron `PluginGitHubInstall.tsx` 1:1:
//! - Step 1: Enter repository (`owner/repo` or `https://github.com/owner/repo`) -> `Download and review`
//! - Step 2: Review release metadata (`rounded-md bg-muted/40 p-3 text-xs`), `PluginPackageDetails`,
//!   trust checkbox (`plugin-github-trust`), and `Back` / `Install` buttons.

use super::plugin_market_actions::format_bytes_short;
use super::sections::package_details::render_manifest_and_permissions;
use super::*;
use netcatty_domain::plugin_market::parse_plugin_github_repository;

pub(super) fn render(
    view: &SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> Option<AnyElement> {
    if !view.state.github_install_open {
        return None;
    }
    let input_owner = window.window_handle().window_id();
    let messages = crate::chrome::i18n::Messages::current(cx);
    let locale = messages.locale();
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let input = UiInputRegistry::ensure(
        "settings.plugins.github",
        &view.state.github_install_input,
        "https://github.com/owner/repo",
        window,
        cx,
    );
    let current = UiInputRegistry::value(input_owner, "settings.plugins.github", cx);
    let parsed = parse_plugin_github_repository(&current);
    let accepted = view.state.github_install_accepted;
    let error = view.state.github_install_error.clone();
    let busy = view.state.plugin_market.github_preparing;
    let preview = view.state.plugin_market.github_preview.clone();

    let conflict_warning = preview.as_ref().and_then(|p| {
        let installed = view.state.plugins.iter().find(|pl| pl.id == p.manifest.id)?;
        let existing_src = &installed.source;
        let expected_id = if p.official_catalog {
            netcatty_domain::plugin_market::OFFICIAL_SOURCE_ID.to_owned()
        } else {
            format!("github:{}", p.origin)
        };
        let same = existing_src.id == expected_id;
        if same {
            None
        } else {
            let existing_label = existing_src.origin.as_ref().unwrap_or(&existing_src.label);
            Some(format!(
                "{} {existing_label}",
                messages.text("settings.plugins.sources.conflict")
            ))
        }
    });

    // <DialogContent className="max-h-[85dvh] overflow-y-auto sm:max-w-xl">
    let mut dialog = NcDialog::new(
        "plugin-github-install",
        messages.text("settings.plugins.github.install"),
        &ui,
    )
    .shadcn_layout()
    .description(messages.text("settings.plugins.github.description"))
    .width(576.)
    .hide_close_button(busy)
    .on_close(cx.listener(|view, _, _, cx| {
        if !view.state.plugin_market.github_preparing {
            view.cancel_github_download(cx);
        }
    }));

    if let Some(preview) = preview {
        // Step 2: Review downloaded manifest & permissions before confirming install
        let commit_short = preview
            .commit
            .as_deref()
            .map(|c| c[..c.len().min(12)].to_owned())
            .unwrap_or_else(|| "—".into());
        let has_conflict = conflict_warning.is_some();

        dialog = dialog
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tokens.foreground)
                            .child(format!(
                                "{} · {}",
                                preview.manifest.name, preview.manifest.version
                            )),
                    )
                    .child(
                        div()
                            .p(px(12.0))
                            .rounded(px(6.0))
                            .bg(tokens.muted.alpha(0.40))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .text_size(px(12.0))
                            .line_height(px(16.0))
                            .text_color(tokens.foreground)
                            .child(if preview.official_catalog {
                                format!("{} · {}", messages.text("settings.plugins.sources.official"), preview.origin)
                            } else {
                                preview.origin.clone()
                            })
                            .child(format!("{} · {commit_short}", preview.tag))
                            .child(format!(
                                "{} · {}",
                                preview.asset_name,
                                format_bytes_short(preview.size)
                            )),
                    ),
            )
            .when_some(conflict_warning, |dlg, msg| {
                dlg.child(
                    div()
                        .text_size(px(14.0))
                        .text_color(tokens.destructive)
                        .child(msg),
                )
            })
            .child(
                div()
                    .text_size(px(12.0))
                    .line_height(px(16.0))
                    .text_color(tokens.muted_foreground)
                    .child(messages.text("settings.plugins.github.review")),
            )
            .child(
                div()
                    .id("plugin-github-review-scroll")
                    .max_h(px(280.0))
                    .overflow_y_scroll()
                    .child(render_manifest_and_permissions(
                        &preview.manifest,
                        Some(&preview.archive_sha256),
                        locale,
                        &tokens,
                    )),
            )
            .child(
                NcCheckbox::new("plugin-github-trust", accepted, &ui)
                    .label(messages.text("settings.plugins.github.accept"))
                    .on_change({
                        let entity = cx.entity().downgrade();
                        move |checked, _, cx| {
                            let _ = entity.update(cx, |view, cx| {
                                view.state.github_install_accepted = checked;
                                cx.notify();
                            });
                        }
                    }),
            )
            .when_some(error, |dlg, err| {
                dlg.child(div().text_sm().text_color(tokens.destructive).child(err))
            })
            .footer(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        NcButton::new("plugin-github-cancel", &ui)
                            .variant(NcButtonVariant::Outline)
                            .size(NcButtonSize::Sm)
                            .disabled(busy)
                            .label(messages.text("common.back"))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.discard_github_review_file_only();
                                view.state.github_install_accepted = false;
                                view.state.github_install_error = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        NcButton::new("plugin-github-confirm", &ui)
                            .size(NcButtonSize::Sm)
                            .disabled(busy || !accepted || has_conflict)
                            .label(if busy {
                                messages.text("settings.plugins.market.installing")
                            } else {
                                messages.text("settings.plugins.github.confirm")
                            })
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.confirm_github_review_install(cx);
                            })),
                    ),
            );
    } else {
        // Step 1: Enter repository URL and download for inspection
        dialog = dialog
            .child(
                NcField::new(messages.text("settings.plugins.github.repository"), &ui)
                    .control(NcInput::new(&input, &ui)),
            )
            .child(
                div()
                    .text_size(px(12.0))
                    .line_height(px(16.0))
                    .text_color(tokens.muted_foreground)
                    .child(match &parsed {
                        Ok(_) => messages.text("settings.plugins.github.formats").to_owned(),
                        Err(_) if current.trim().is_empty() => {
                            messages.text("settings.plugins.github.formats").to_owned()
                        }
                        Err(message) => (*message).to_owned(),
                    }),
            )
            .when(busy, |dlg| {
                let pct = view
                    .state
                    .github_download_percent
                    .map(|p| format!(" ({p}%)"))
                    .unwrap_or_default();
                dlg.child(
                    div()
                        .text_size(px(14.0))
                        .text_color(tokens.muted_foreground)
                        .child(format!("{}{pct}", messages.text("settings.plugins.github.busy"))),
                )
            })
            .when_some(error, |dlg, error| {
                dlg.child(div().text_sm().text_color(tokens.destructive).child(error))
            })
            .footer(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        NcButton::new("plugin-github-cancel", &ui)
                            .variant(NcButtonVariant::Outline)
                            .size(NcButtonSize::Sm)
                            .disabled(busy)
                            .label(messages.text("common.cancel"))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.cancel_github_download(cx);
                            })),
                    )
                    .child(
                        NcButton::new("plugin-github-confirm", &ui)
                            .size(NcButtonSize::Sm)
                            .disabled(parsed.is_err() || busy)
                            .label(messages.text("settings.plugins.github.download"))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                let raw = UiInputRegistry::value(
                                    input_owner,
                                    "settings.plugins.github",
                                    &*cx,
                                );
                                match parse_plugin_github_repository(&raw) {
                                    Ok(_) => view.prepare_github_review(raw, cx),
                                    Err(message) => {
                                        view.state.github_install_error = Some(message.to_owned());
                                        cx.notify();
                                    }
                                }
                            })),
                    ),
            );
    }

    Some(dialog.into_any_element())
}
