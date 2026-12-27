use super::*;

pub(super) fn format_cards<V: 'static>(
    ui: &UiTokens,
    viewport_width: f32,
    enabled: bool,
    action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    let messages = Messages::current(cx);
    let formats = [
        ("putty", "PuTTY", "import/putty.png", ImportFormat::PuttyReg),
        (
            "mobaxterm",
            "MobaXterm",
            "import/moba.jpg",
            ImportFormat::MobaxtermIni,
        ),
        ("csv", "CSV", "import/csv.png", ImportFormat::Csv),
        (
            "rdp",
            messages.text("vault.import.rdp.label"),
            "import/rdp.svg",
            ImportFormat::RdpFile,
        ),
        (
            "securecrt",
            "SecureCRT",
            "import/securecrt.png",
            ImportFormat::SecureCrt,
        ),
        (
            "finalshell",
            "FinalShell",
            "import/file.png",
            ImportFormat::FinalShell,
        ),
        (
            "ssh-config",
            "ssh_config",
            "import/file.png",
            ImportFormat::OpenSshConfig,
        ),
    ];
    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .w_full()
        .child(
            div()
                .w_full()
                .text_center()
                .text_size(px(14.))
                .line_height(px(20.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(ui.muted_foreground)
                .child(messages.text("vault.import.chooseFormat")),
        )
        .child(
            div()
                .grid()
                .grid_cols(if viewport_width >= 640. { 3 } else { 2 })
                .gap(px(12.))
                .children(formats.into_iter().map(|(id, label, artwork, format)| {
                    let selector = format!("vault-import-format-{id}");
                    let trigger = action.clone();
                    let hover = ui.muted.alpha(0.30);
                    let border = ui.border;
                    let primary = ui.primary;
                    let badge = id == "rdp";
                    let art = div()
                        .h(px(if badge { 56. } else { 64. }))
                        .w(px(if id == "mobaxterm" { 64. } else { 56. }))
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(badge, |el| {
                            el.rounded(px(16.))
                                .bg(rgb(0x3b82f6).alpha(0.08))
                                .border_1()
                                .border_color(rgb(0x3b82f6).alpha(0.15))
                        })
                        .child(
                            img(artwork)
                                .w(px(if badge {
                                    44.
                                } else if id == "mobaxterm" {
                                    64.
                                } else {
                                    56.
                                }))
                                .h(px(if badge { 44. } else { 48. }))
                                .object_fit(ObjectFit::Contain),
                        );
                    div()
                        .id(SharedString::from(selector.clone()))
                        .debug_selector(move || selector.clone())
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(12.))
                        .px(px(12.))
                        .py(px(16.))
                        .rounded(px(16.))
                        .border_1()
                        .border_color(border.alpha(0.60))
                        .bg(ui.background)
                        .role(Role::Button)
                        .aria_label(label)
                        .when(!enabled, |el| el.opacity(0.5))
                        .when(enabled, |el| {
                            el.focusable()
                                .tab_index(0)
                                .focus_visible(move |s| s.border_color(primary))
                                .hover(move |s| s.bg(hover).border_color(border))
                                .cursor_pointer()
                                .on_click(cx.listener(move |view, _, w, cx| {
                                    trigger(view, VaultAction::SelectImportFormat(format), w, cx)
                                }))
                        })
                        .child(
                            div()
                                .h(px(64.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(art),
                        )
                        .child(
                            div()
                                .text_size(px(14.))
                                .line_height(px(20.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(ui.foreground)
                                .child(label),
                        )
                })),
        )
        .child(
            div()
                .text_size(px(12.))
                .line_height(px(16.))
                .text_center()
                .text_color(ui.muted_foreground)
                .child(messages.text("vault.import.remoteDesktopTip")),
        )
        .into_any_element()
}

pub(crate) fn heading(
    step: ImportStep,
    title: &'static str,
    subtitle: &'static str,
    ui: &UiTokens,
) -> Div {
    let source = matches!(step, ImportStep::Source(_));
    let destination = step == ImportStep::Destination;
    let art = if step == ImportStep::Source(ImportFormat::SecureCrt) {
        "import/securecrt.png"
    } else {
        "import/file.png"
    };
    div()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .text_center()
        .gap(px(6.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .size(px(if destination { 48. } else { 56. }))
                .when(!source, |el| {
                    el.rounded(px(16.))
                        .bg(ui.muted.alpha(0.60))
                        .border_1()
                        .border_color(ui.border.alpha(0.6))
                })
                .when_else(
                    destination,
                    |el| {
                        el.child(
                            Icon::new(IconName::FolderTree)
                                .size(px(24.))
                                .text_color(ui.muted_foreground),
                        )
                    },
                    |el| {
                        el.child(
                            img(art)
                                .size(px(if source { 40. } else { 32. }))
                                .object_fit(ObjectFit::Contain),
                        )
                    },
                ),
        )
        .child(
            div()
                .text_size(px(if source || destination { 18. } else { 20. }))
                .line_height(px(28.))
                .text_color(ui.foreground)
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .when(!subtitle.is_empty(), |el| {
            el.child(
                div()
                    .max_w(px(576.))
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .text_color(ui.muted_foreground)
                    .child(subtitle),
            )
        })
}

pub(super) fn choice(
    ui: &UiTokens,
    id: &'static str,
    label: &'static str,
    desc: &'static str,
    step: ImportStep,
) -> Stateful<Div> {
    let key = format!("vault-import-option-{id}");
    let source = matches!(step, ImportStep::Source(_));
    let primary = ui.primary;
    let recommended = matches!(id, "auto" | "managed" | "folder");
    let border = if recommended { primary } else { ui.border };
    let hover = if recommended {
        primary.alpha(0.1)
    } else {
        ui.muted.alpha(0.3)
    };
    let icon = match id {
        "folder" => IconName::FolderOpen,
        "file" => IconName::FileText,
        "managed" => IconName::FileSymlink,
        _ => IconName::Import,
    };
    div()
        .id(SharedString::from(key.clone()))
        .debug_selector(move || key.clone())
        .role(Role::Button)
        .aria_label(label)
        .aria_description(desc)
        .focusable()
        .tab_index(0)
        .border_1()
        .border_color(border.alpha(0.6))
        .rounded(px(16.))
        .px(px(if source { 12. } else { 16. }))
        .py(px(if step == ImportStep::SshMode {
            24.
        } else {
            20.
        }))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(if source { 10. } else { 12. }))
        .bg(if recommended {
            primary.alpha(0.05)
        } else {
            ui.background
        })
        .cursor_pointer()
        .hover(move |s| s.bg(hover).border_color(border))
        .focus_visible(move |s| s.border_color(primary))
        .child(
            div()
                .size(px(if source { 44. } else { 48. }))
                .flex_shrink_0()
                .rounded(px(12.))
                .flex()
                .items_center()
                .justify_center()
                .bg(if recommended {
                    primary.alpha(0.1)
                } else {
                    ui.muted.alpha(0.6)
                })
                .child(
                    Icon::new(icon)
                        .size(px(if source { 20. } else { 24. }))
                        .text_color(if recommended {
                            primary
                        } else {
                            ui.muted_foreground
                        }),
                ),
        )
        .child(
            div()
                .text_size(px(14.))
                .line_height(px(20.))
                .text_center()
                .font_weight(FontWeight::MEDIUM)
                .text_color(ui.foreground)
                .child(label),
        )
        .child(
            div()
                .w_full()
                .text_size(px(12.))
                .line_height(px(16.))
                .text_center()
                .text_color(ui.muted_foreground)
                .child(desc),
        )
}

pub(super) fn footer<V: 'static>(
    ui: &UiTokens,
    messages: Messages,
    summary: String,
    action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> Div {
    let download = action.clone();
    let title = messages.text("vault.import.destination.settings");
    let tip = format!("{title}: {summary}");
    let label = messages.text("vault.import.csv.downloadTemplate");
    let fg = ui.foreground;
    div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .border_t_1()
        .border_color(ui.border.alpha(0.6))
        .pt(px(8.))
        .text_size(px(12.))
        .line_height(px(16.))
        .child(
            div()
                .id("vault-import-destination")
                .debug_selector(|| "vault-import-destination".into())
                .role(Role::Button)
                .aria_label(tip.clone())
                .focusable()
                .tab_index(0)
                .tooltip(move |w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx)
                })
                .min_w_0()
                .max_w(relative(0.6))
                .flex()
                .items_center()
                .gap(px(6.))
                .cursor_pointer()
                .text_color(ui.muted_foreground.alpha(0.8))
                .hover(move |s| s.text_color(fg))
                .on_click(cx.listener(move |v, _, w, cx| {
                    action(
                        v,
                        VaultAction::SetImportStep(ImportStep::Destination),
                        w,
                        cx,
                    )
                }))
                .child(Icon::new(IconName::FolderTree).size(px(14.)))
                .child(div().min_w_0().truncate().child(title))
                .child("·")
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(fg.alpha(0.9))
                        .child(summary),
                ),
        )
        .child(
            div()
                .id("vault-import-csv-template")
                .debug_selector(|| "vault-import-csv-template".into())
                .role(Role::Button)
                .aria_label(label)
                .focusable()
                .tab_index(0)
                .cursor_pointer()
                .text_color(ui.primary)
                .hover(|s| s.underline())
                .on_click(cx.listener(move |v, _, w, cx| {
                    download(v, VaultAction::DownloadImportTemplate, w, cx)
                }))
                .child(label),
        )
}
