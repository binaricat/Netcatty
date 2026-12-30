use super::*;
use domain::SystemStatusTone;

pub(super) fn spinning_icon(id: impl Into<ElementId>, icon: IconName, size: f32) -> AnyElement {
    Icon::new(icon)
        .size(px(size))
        .with_animation(
            id,
            Animation::new(std::time::Duration::from_secs(1)).repeat(),
            |icon, progress| icon.rotate(percentage(progress)),
        )
        .into_any_element()
}

pub(super) fn loading_message(tokens: &NetcattyTokens, label: &'static str) -> AnyElement {
    div()
        .min_h(px(180.))
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .text_size(px(12.))
        .line_height(px(16.))
        .text_color(tokens.muted_foreground)
        .child(
            div()
                .opacity(0.7)
                .child(spinning_icon("sp-list-spin", IconName::LoaderCircle, 18.)),
        )
        .child(label)
        .into_any_element()
}

pub(super) fn list_row(tokens: &NetcattyTokens, title: String, subtitle: String) -> Div {
    div()
        .w_full()
        .min_h(px(44.))
        .flex_shrink_0()
        .pl(px(12.))
        .pr(px(10.))
        .py(px(10.))
        .border_b_1()
        .border_color(tokens.border.alpha(0.3))
        .flex()
        .items_center()
        .gap(px(10.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.foreground)
                        .truncate()
                        .child(title),
                )
                .when(!subtitle.is_empty(), |el| {
                    el.child(
                        div()
                            .text_size(px(10.))
                            .line_height(px(15.))
                            .text_color(tokens.muted_foreground)
                            .truncate()
                            .child(subtitle),
                    )
                }),
        )
}

pub(super) fn list_badge(
    label: impl Into<SharedString>,
    tone: SystemStatusTone,
    tokens: &NetcattyTokens,
) -> Div {
    let dark = tokens.resolved_mode == crate::theme::ResolvedThemeMode::Dark;
    let color = match (tone, dark) {
        (SystemStatusTone::Success, false) => 0x009966,
        (SystemStatusTone::Warning, false) => 0xe17100,
        (SystemStatusTone::Muted, false) => 0x62748e,
        (SystemStatusTone::Success, true) => 0x00d492,
        (SystemStatusTone::Warning, true) => 0xffb900,
        (SystemStatusTone::Muted, true) => 0x90a1b9,
    };
    div()
        .min_w(px(52.))
        .h(px(24.))
        .px(px(8.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(rgb(color))
        .text_color(rgb(if dark { 0x020618 } else { 0xffffff }))
        .text_size(px(10.))
        .line_height(px(15.))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .child(label.into())
}

pub(super) fn list_action(
    id: impl Into<ElementId>,
    icon: IconName,
    label: impl Into<SharedString>,
    tokens: &NetcattyTokens,
    dispatch: SidePanelDispatcher,
    action: SidePanelAction,
) -> Stateful<Div> {
    let label = label.into();
    let destructive = matches!(icon, IconName::Skull)
        || matches!(action, SidePanelAction::SystemRequestConfirm(SystemConfirmAction::DockerRemoveImage { .. }));
    let small = matches!(
        action,
        SidePanelAction::SystemForwardListener { .. }
    ) && matches!(icon, IconName::Square);
    let (bg, fg) = if destructive {
        (tokens.destructive.alpha(0.2), tokens.destructive)
    } else {
        (tokens.muted, tokens.foreground)
    };
    div()
        .id(id)
        .role(Role::Button)
        .tab_index(0)
        .aria_label(label.clone())
        .size(px(24.))
        .flex_shrink_0()
        .rounded_full()
        .bg(tokens.muted.alpha(0.6))
        .text_color(tokens.muted_foreground)
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .tooltip(move |w, cx| netcatty_ui::controls::text_tooltip(label.clone()).build(w, cx))
        .hover(move |s| s.bg(bg).text_color(fg))
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            dispatch(action.clone(), window, cx);
        })
        .child(Icon::new(icon).size(px(if small { 10. } else { 12. })))
}

fn process_bar(tokens: &NetcattyTokens, label: &'static str, value: f32) -> Div {
    let percent = if value.is_finite() {
        value.clamp(0., 100.)
    } else {
        0.
    };
    let color = if percent > 85. {
        tokens.destructive.alpha(0.8)
    } else if percent > 60. {
        Hsla::from(rgb(AMBER_500)).alpha(0.8)
    } else {
        tokens.primary.alpha(0.75)
    };
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(div().w(px(28.)).child(label))
        .child(
            div()
                .flex_1()
                .min_w(px(48.))
                .h(px(4.))
                .rounded_full()
                .bg(tokens.muted.alpha(0.5))
                .child(
                    div()
                        .h_full()
                        .w(relative(percent / 100.))
                        .rounded_full()
                        .bg(color),
                ),
        )
        .child(div().w(px(40.)).text_right().child(if value.is_finite() {
            format!("{value:.1}%")
        } else {
            "--".into()
        }))
}

pub(super) fn process_detail(
    row: &ProcessRow,
    tokens: &NetcattyTokens,
    messages: crate::chrome::i18n::Messages,
) -> Div {
    let item = |key, value: String| {
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .child(format!("{}: {value}", messages.text(key)))
    };
    let elapsed = if row.elapsed.is_empty() {
        "—"
    } else {
        &row.elapsed
    };
    div()
        .w_full()
        .h(px(process_viewport::DETAIL_HEIGHT))
        .flex_shrink_0()
        .px(px(12.))
        .py(px(8.))
        .bg(tokens.muted.alpha(0.2))
        .border_b_1()
        .border_color(tokens.border.alpha(0.4))
        .overflow_hidden()
        .text_size(px(10.))
        .line_height(px(15.))
        .text_color(tokens.muted_foreground)
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .flex()
                .gap(px(12.))
                .child(item("systemManager.processes.ppid", row.ppid.to_string()))
                .child(item("systemManager.processes.stat", row.state.clone())),
        )
        .child(
            div()
                .flex()
                .gap(px(12.))
                .child(item("systemManager.processes.elapsed", elapsed.into()))
                .child(item(
                    "systemManager.processes.rss",
                    domain::format_kb(row.rss_kb),
                )),
        )
        .child(div().flex().mb(px(4.)).child(item(
            "systemManager.processes.vsz",
            domain::format_kb(row.vsz_kb),
        )))
        .child(process_bar(tokens, "CPU", row.cpu_pct))
        .child(process_bar(tokens, "MEM", row.mem_pct))
}
