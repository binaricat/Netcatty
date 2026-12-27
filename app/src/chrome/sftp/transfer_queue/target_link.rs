use super::*;

pub(in crate::chrome::sftp) struct TransferTextTip {
    pub(in crate::chrome::sftp) field: &'static str,
    pub(in crate::chrome::sftp) text: SharedString,
    pub(in crate::chrome::sftp) ui: UiTokens,
}

impl Render for TransferTextTip {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .debug_selector(|| format!("{}-tip", self.field))
            .max_w((window.viewport_size().width - px(16.)).clamp(px(1.), px(448.)))
            .px(px(12.))
            .py(px(6.))
            .rounded(px(6.))
            .bg(self.ui.primary)
            .text_color(self.ui.primary_foreground)
            .text_size(px(12.))
            .line_height(px(18.))
            .whitespace_normal()
            .shadow_md()
            .child(self.text.clone())
    }
}

fn label_text(
    field: &'static str,
    text: String,
    color: Hsla,
    ui: UiTokens,
    name: bool,
) -> impl IntoElement {
    let text = SharedString::from(text);
    div()
        .id(field)
        .debug_selector(|| field.into())
        .min_w_0()
        .truncate()
        .text_size(px(11.))
        .when(name, |el| {
            el.text_size(px(12.))
                .line_height(px(20.))
                .font_weight(FontWeight::MEDIUM)
        })
        .text_color(color)
        .child(text.clone())
        .tooltip_show_delay(ROW_TOOLTIP_DELAY)
        .tooltip(move |_, cx| {
            cx.new(|_| TransferTextTip {
                field,
                text: text.clone(),
                ui,
            })
            .into()
        })
}

pub(super) fn title<V: 'static>(
    item: &SftpTransferItem,
    reveal: Option<SftpAction>,
    tokens: &NetcattyTokens,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let fg = tokens.foreground;
    let ring = tokens.primary.alpha(0.5);
    let muted = tokens.muted_foreground;
    let id = format!("sftp-tx-title-{}", item.id);
    let label = netcatty_ui::i18n::Messages::current(cx).text("sftp.transfers.openTargetFolder");
    let color = if reveal.is_some() {
        tokens.primary.alpha(0.8)
    } else {
        muted
    };
    div()
        .id(SharedString::from(id.clone()))
        .debug_selector(move || id.clone())
        .when_some(reveal, |row, action| {
            row.role(Role::Button)
                .aria_label(format!("{label}: {}", item.file_name))
                .focusable()
                .tab_index(0)
                .rounded(px(2.))
                .focus_visible(move |s| s.shadow(vec![
                    BoxShadow::new(px(0.), px(0.), ring).spread_radius(px(1.))
                ]))
                .cursor_pointer()
                .hover(move |style| style.bg(color.alpha(0.05)))
                .on_click(cx.listener(move |view, _, window, cx| {
                    on_action(view, action.clone(), window, cx)
                }))
        })
        .flex_1()
        .min_w_0()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .child(label_text(
            "sftp-tx-name",
            item.file_name.clone(),
            fg,
            to_ui_tokens(tokens),
            true,
        ))
        .child(
            Icon::new(IconName::ArrowRight)
                .size(px(11.0))
                .text_color(muted.alpha(0.7)),
        )
        .child(label_text(
            "sftp-tx-target",
            item.target_directory(),
            color,
            to_ui_tokens(tokens),
            false,
        ))
}
