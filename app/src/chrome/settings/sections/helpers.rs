use crate::chrome::settings::sidebar_search::SearchTarget as _;
use super::*;

pub(super) const KEYWORD_HIGHLIGHT_SWATCHES: &[(&str, &str)] = &[
    ("Red", "#F87171"),
    ("Amber", "#FBBF24"),
    ("Emerald", "#34D399"),
    ("Blue", "#3B82F6"),
    ("Violet", "#A78BFA"),
    ("Cyan", "#22D3EE"),
];

pub(in crate::chrome::settings) fn render_active_section(
    view: &SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    match view.active_tab {
        SettingsTab::Application => render_application_tab(view, cx).into_any_element(),
        SettingsTab::Plugins => render_plugins_tab(view, window, cx).at_setting("plugins-root", view, cx),
        SettingsTab::Appearance => render_appearance_tab(view, window, cx).into_any_element(),
        SettingsTab::Terminal => render_terminal_tab(view, window, cx).into_any_element(),
        SettingsTab::Shortcuts => render_shortcuts_tab(view, cx).into_any_element(),
        SettingsTab::Sftp => tab_sftp::render_sftp_tab(view, window, cx).into_any_element(),
        SettingsTab::Ai => tab_ai::render_ai_tab(view, window, cx).into_any_element(),
        SettingsTab::SyncCloud => tab_sync::render_sync_tab(view, window, cx).into_any_element(),
        SettingsTab::System => tab_system::render_system_tab(view, window, cx).into_any_element(),
    }
}

// ============================================================================
// Shared `netcatty-ui` Settings Primitives (`settings-ui.tsx` 1:1)
// ============================================================================

pub(in crate::chrome::settings) fn padded_tools_card(tokens: &NetcattyTokens) -> Div {
    div().w_full().flex().flex_col().p(px(16.)).gap(px(12.))
        .rounded(px(10.)).border_1().border_color(tokens.border).bg(tokens.card)
}

pub(in crate::chrome::settings) fn section_header(tokens: &NetcattyTokens, title: impl Into<SharedString>) -> Div {
    div()
        .min_h(px(24.0))
        .flex()
        .items_center()
        .text_size(px(14.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(tokens.foreground)
        .child(title.into())
}

pub(in crate::chrome::settings) fn section_block(
    tokens: &NetcattyTokens,
    title: impl Into<SharedString>,
    body: impl IntoElement,
) -> Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(section_header(tokens, title))
        .child(body)
}

pub(in crate::chrome::settings) fn setting_card(tokens: &NetcattyTokens, rows: Vec<AnyElement>) -> NcSettingCard {
    let ui = to_ui_tokens(tokens);
    let mut card = NcSettingCard::new(&ui);
    for row in rows {
        card = card.row(row);
    }
    card
}

/// System sections using the desktop card's space-y-4 py-4 layout.
pub(in crate::chrome::settings) fn spaced_setting_card(
    tokens: &NetcattyTokens,
    rows: Vec<AnyElement>,
) -> NcSettingCard {
    let group = div().w_full().flex().flex_col()
        .py(px(16.)).gap(px(16.)).children(rows);
    setting_card(tokens, vec![group.into_any_element()])
}

pub(in crate::chrome::settings) fn setting_footer(
    tokens: &NetcattyTokens,
    title: &'static str,
    detail: impl Into<SharedString>,
    actions: impl IntoElement,
) -> Div {
    div().w_full().flex().items_center().justify_between().gap(px(12.))
        .child(div().flex_1().min_w_0().flex().flex_col()
            .child(div().font_weight(FontWeight::MEDIUM).text_size(px(14.))
                .line_height(px(20.)).child(title))
            .child(div().text_size(px(12.)).line_height(px(16.))
                .text_color(tokens.muted_foreground).child(detail.into())))
        .child(actions)
}

pub(in crate::chrome::settings) fn setting_row(
    tokens: &NetcattyTokens,
    label: impl Into<SharedString>,
    description: Option<&str>,
    control: impl IntoElement,
) -> AnyElement {
    let ui = to_ui_tokens(tokens);
    let mut row = NcSettingRow::new(label, &ui).control(control);
    if let Some(desc) = description {
        row = row.description(desc.to_string());
    }
    row.into_any_element()
}

pub(super) fn keepalive_setting(
    view: &SettingsWindowView,
    tokens: &NetcattyTokens,
    interval: bool,
    cx: &App,
) -> AnyElement {
    let (anchor, label, desc, field) = if interval {
        (
            "terminal-keepalive-interval",
            "settings.terminal.connection.keepaliveInterval",
            "settings.terminal.connection.keepaliveInterval.desc",
            &view.keepalive_fields[0],
        )
    } else {
        (
            "terminal-keepalive-count-max",
            "settings.terminal.connection.keepaliveCountMax",
            "settings.terminal.connection.keepaliveCountMax.desc",
            &view.keepalive_fields[1],
        )
    };
    let m = netcatty_ui::i18n::Messages::current(cx);
    let (id, range) = if interval {
        ("terminal-keepalive-interval-input", 0..=3600)
    } else {
        ("terminal-keepalive-count-max-input", 1..=100)
    };
    let control = super::super::terminal_limits::number_input(
        div().id(id).debug_selector(move || id.into()),
        id, field, tokens, m.text(label), (*range.start(), *range.end(), 1),
    ).w(px(96.));
    super::super::keyboard::settings_anchor(
        div().id(anchor).child(setting_row(
            tokens,
            m.text(label),
            Some(m.text(desc)),
            control,
        )),
        anchor,
        field.focus_handle(cx),
        view,
        tokens,
        cx,
    )
}

pub(in crate::chrome::settings) fn view_value_cb<T: 'static>(
    cx: &Context<SettingsWindowView>,
    f: impl Fn(&mut SettingsWindowView, T, &mut Window, &mut Context<SettingsWindowView>) + 'static,
) -> impl Fn(T, &mut Window, &mut App) + 'static {
    let entity = cx.entity().downgrade();
    move |val: T, window: &mut Window, app: &mut App| {
        let _ = entity.update(app, |this, cx| {
            f(this, val, window, cx);
        });
    }
}

pub(super) fn completion_setting_rows(view:&SettingsWindowView,tokens:&NetcattyTokens,cx:&mut Context<SettingsWindowView>)->Vec<AnyElement>{
    let m=netcatty_ui::i18n::Messages::current(cx);
    let state=&view.state;
    let ui=to_ui_tokens(tokens);
    let mut rows=Vec::new();
    let save=|view:&mut SettingsWindowView,cx:&mut Context<SettingsWindowView>|{
        view.persist_settings(cx);
        if let Some(rt)=view.settings_runtime.as_ref(){cx.set_global(netcatty_terminal::autocomplete::Preferences::from(&rt.settings().terminal_settings));}
        cx.notify();
    };
    for (id,anchor,label,desc,value) in [
        ("term-autocomplete","terminal-autocomplete-enabled","settings.terminal.autocomplete.enabled","settings.terminal.autocomplete.enabled.desc",state.terminal_autocomplete),
        ("term-autocomplete-ghost","terminal-autocomplete-ghost-text","settings.terminal.autocomplete.ghostText","settings.terminal.autocomplete.ghostText.desc",state.completion_ghost),
        ("term-autocomplete-popup","terminal-autocomplete-popup-menu","settings.terminal.autocomplete.popupMenu","settings.terminal.autocomplete.popupMenu.desc",state.completion_popup),
        ("term-autocomplete-snippets","terminal-autocomplete-show-snippets","settings.terminal.autocomplete.showSnippets","settings.terminal.autocomplete.showSnippets.desc",state.completion_snippets)
    ] {
        let toggle=NcSwitch::new(id,value,&ui).size(NcSwitchSize::Compact).disabled(id!="term-autocomplete"&&!state.terminal_autocomplete).on_change(view_value_cb(cx,move|v,value,_,cx|{
            match id{
                "term-autocomplete"=>v.state.terminal_autocomplete=value,
                "term-autocomplete-ghost"=>{v.state.completion_ghost=value;if value{v.state.completion_popup=false}},
                "term-autocomplete-popup"=>{v.state.completion_popup=value;if value{v.state.completion_ghost=false}},
                _=>v.state.completion_snippets=value
            }
            save(v,cx)
        }));
        rows.push(setting_row(tokens,m.text(label),Some(m.text(desc)),toggle).at_setting(anchor,view,cx));
    }
    let selected=if state.completion_host_only{"host"}else{"global"};
    let options=[("host",m.text("settings.terminal.autocomplete.historyScope.host")),("global",m.text("settings.terminal.autocomplete.historyScope.global"))];
    let selector=if state.terminal_autocomplete{
        render_select_dropdown("term-autocomplete-scope",view,tokens,selected,&options,192.,move|v,value,_,cx|{v.state.completion_host_only=value.as_ref()=="host";save(v,cx)},cx).into_any_element()
    }else{div().w(px(192.)).child(NcSelectTrigger::new("term-autocomplete-scope",options[usize::from(!state.completion_host_only)].1,&ui).settings_style().h(36.).disabled(true)).into_any_element()};
    rows.insert(3,setting_row(tokens,m.text("settings.terminal.autocomplete.historyScope"),Some(m.text("settings.terminal.autocomplete.historyScope.desc")),selector).at_setting("terminal-autocomplete-history-scope",view,cx));
    rows
}
pub(in crate::chrome::settings) fn render_toggle(
    id: impl Into<ElementId>,
    tokens: &NetcattyTokens,
    checked: bool,
    on_toggle: impl Fn(&mut SettingsWindowView, &mut Window, &mut Context<SettingsWindowView>) + 'static,
    cx: &mut Context<SettingsWindowView>,
) -> NcSwitch {
    let ui = to_ui_tokens(tokens);
    NcSwitch::new(id, checked, &ui)
        .size(NcSwitchSize::Compact)
        .on_change(view_value_cb(cx, move |this, _: bool, window, cx| {
            on_toggle(this, window, cx);
            cx.notify();
        }))
}

/// Real select dropdown backed by `NcSelectTrigger` + `NcSelectPopover`.
/// - First click opens the popover (and closes any other open select popover).
/// - Second click on the same trigger closes it (`toggle_select_popover`).
/// - Selecting an option runs `on_select`, closes the popover, and notifies.
/// - Clicking outside or pressing `Escape` dismisses it via `SettingsWindowView`.
pub(in crate::chrome::settings) fn render_select_dropdown(
    id: &'static str,
    view: &SettingsWindowView,
    tokens: &NetcattyTokens,
    current_value: impl Into<SharedString>,
    options: &[(&'static str, &'static str)],
    min_width: f32,
    on_select: impl Fn(&mut SettingsWindowView, SharedString, &mut Window, &mut Context<SettingsWindowView>)
        + 'static,
    cx: &mut Context<SettingsWindowView>,
) -> impl IntoElement {
    render_icon_select_dropdown(id,view,tokens,current_value,options,min_width,|_|None,on_select,cx)
}

pub(in crate::chrome::settings) fn render_icon_select_dropdown(
    id: &'static str,
    view: &SettingsWindowView,
    tokens: &NetcattyTokens,
    current_value: impl Into<SharedString>,
    options: &[(&'static str, &'static str)],
    min_width: f32,
    image: fn(&str)->Option<&'static str>,
    on_select: impl Fn(&mut SettingsWindowView, SharedString, &mut Window, &mut Context<SettingsWindowView>)
        + 'static,
    cx: &mut Context<SettingsWindowView>,
) -> impl IntoElement {
    let current_val: SharedString = current_value.into();
    let current_label: SharedString = options
        .iter()
        .find(|(val, _)| *val == current_val.as_ref())
        .map(|(_, label)| SharedString::from(*label))
        .unwrap_or_else(|| current_val.clone());
    let pop_options: Vec<NcSelectOption> = options
        .iter()
        .map(|(val,label)|{let mut opt=NcSelectOption::new(*val,*label);opt.image=image(val);opt})
        .collect();

    render_settings_select(id, view, tokens, current_val.clone(), current_label, pop_options,
        SelectLayout::Auto(min_width), image(current_val.as_ref()), on_select, cx)
}

pub(in crate::chrome::settings) fn render_select_owned_dropdown(
    id: &str,
    view: &SettingsWindowView,
    tokens: &NetcattyTokens,
    current_value: impl Into<SharedString>,
    options: Vec<(String, String)>,
    min_width: f32,
    on_select: impl Fn(&mut SettingsWindowView, SharedString, &mut Window, &mut Context<SettingsWindowView>)
        + 'static,
    cx: &mut Context<SettingsWindowView>,
) -> impl IntoElement {
    let current_val: SharedString = current_value.into();
    let current_label: SharedString = options
        .iter()
        .find(|(val, _)| val.as_str() == current_val.as_ref())
        .map(|(_, label)| SharedString::from(label.clone()))
        .unwrap_or_else(|| {
            if current_val.is_empty() {
                SharedString::from("Auto")
            } else {
                current_val.clone()
            }
        });
    let pop_options: Vec<NcSelectOption> = options
        .into_iter()
        .map(|(val, label)| NcSelectOption::new(val, label))
        .collect();

    render_settings_select(id, view, tokens, current_val, current_label, pop_options,
        SelectLayout::Auto(min_width), None, on_select, cx)
}

pub(in crate::chrome::settings) enum SelectLayout {
    Auto(f32),
    Fixed { width: f32, disabled: bool },
    FullWidth,
    CompactFullWidth,
    TableCell,
}

pub(in crate::chrome::settings) fn render_settings_select(
    id: &str,
    view: &SettingsWindowView,
    tokens: &NetcattyTokens,
    current: SharedString,
    label: SharedString,
    options: Vec<NcSelectOption>,
    layout: SelectLayout,
    image: Option<&'static str>,
    on_select: impl Fn(&mut SettingsWindowView, SharedString, &mut Window, &mut Context<SettingsWindowView>)
        + 'static,
    cx: &mut Context<SettingsWindowView>,
) -> impl IntoElement {
    let layout = match (layout, id) {
        (_, "sync-webdav-auth") => SelectLayout::FullWidth,
        (SelectLayout::Auto(width), "sys-app-lock-timeout" | "term-workspace-focus" | "term-autocomplete-scope" | "term-password-assist" | "term-local-shell" | "term-right-click" | "term-middle-click" | "term-dynamic-tab-title"
            | "term-disconnected-notice" | "term-tab-double-click" | "term-osc-notifications"
            | "term-osc52-clipboard" | "term-link-modifier" | "term-host-info-bar-title-mode" | "term-default-proxy-profile") =>
            SelectLayout::Fixed { width, disabled: false },
        (other, _) => other,
    };
    let (min_width, trigger_height) = match layout {
        SelectLayout::Auto(width) | SelectLayout::Fixed { width, .. } => (width, 36.),
        SelectLayout::FullWidth => (0., 40.),
        SelectLayout::CompactFullWidth => (0., 32.),
        SelectLayout::TableCell => (0., 28.),
    };
    let ui = to_ui_tokens(tokens);
    let disabled = matches!(layout, SelectLayout::Fixed { disabled: true, .. });
    let fixed = matches!(layout, SelectLayout::Fixed { .. });
    let open = !disabled && view.open_select_id.as_deref() == Some(id);
    let focus = view.select_trigger(id, cx);
    let key_id = id.to_owned();
    let click_id = id.to_owned();
    let popover_id = format!("{id}-popover");
    let select_id = id.to_owned();
    let selected = options
        .iter()
        .position(|option| option.value == current && !option.disabled)
        .or_else(|| options.iter().position(|option| !option.disabled))
        .unwrap_or(0);
    let count = options.len();
    div()
        .relative()
        .min_w(px(min_width))
        .when(fixed, |el| el.w(px(min_width)))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_key_down(cx.listener(move |view, event: &KeyDownEvent, window, cx| {
            if !disabled && !open
                && focus.is_focused(window)
                && matches!(
                    event.keystroke.key.as_str(),
                    "space" | "enter" | "down" | "up"
                )
            {
                view.toggle_keyboard_select(&key_id, count, selected, window, cx);
                window.prevent_default();
                cx.stop_propagation();
            }
        }))
        .child(
            match layout {
                SelectLayout::Auto(_) => NcSelectTrigger::new(SharedString::from(id.to_owned()), label, &ui)
                    .settings_style().fit_content()
                    .h(if id.starts_with("sftp-ext") || id.starts_with("rd-record-") || matches!(id, "session-log-format-control" | "sys-startup-landing" | "sys-network-proxy" | "ai-web-search-provider" | "ai-tool-integration" | "ai-external-mcp-mode" | "mcp-format" | "term-font-weight" | "term-font-weight-bold" | "term-link-browser" | "term-workspace-focus" | "sftp-double-click" | "sftp-view-mode" | "sftp-tree-folder" | "sftp-default-opener") { trigger_height } else { 40. }),
                SelectLayout::Fixed { .. } => NcSelectTrigger::new(SharedString::from(id.to_owned()), label, &ui)
                    .settings_style().h(trigger_height).disabled(disabled).placeholder(current.is_empty()),
                SelectLayout::FullWidth | SelectLayout::CompactFullWidth => NcSelectTrigger::new(SharedString::from(id.to_owned()), label, &ui)
                    .settings_style().h(trigger_height),
                SelectLayout::TableCell => NcSelectTrigger::new(SharedString::from(id.to_owned()), label, &ui)
                    .h(trigger_height),
            }
                .when(!disabled, |el| el.focus_handle(view.select_trigger(id, cx)))
                .open(open)
                .image(image)
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.toggle_keyboard_select(&click_id, count, selected, window, cx)
                })),
        )
        .when(open, |el| {
            el.child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(trigger_height + 8.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        NcSelectPopover::new(
                            SharedString::from(popover_id),
                            options,
                            &ui,
                        )
                        .when(
                            view.state.sync_provider_dialog.is_some()
                                || view.state.mcp_dialog.is_some()
                                || id == "ai-adv-reasoning-effort"
                                || (id.starts_with("pset-") && view.plugin_preferences.is_some()),
                            |popover| popover.in_dialog(),
                        )
                        .selected(current)
                        .settings_style()
                        .when(view.agent_dialog.is_some(), |popover| popover.in_dialog())
                        .min_w(min_width.max(192.0))
                        .max_h(320.0)
                        .active_index(Some(view.select_active))
                        .option_focus(view.select_options.clone(), view.select_scroll.clone())
                        .on_active_change(view_value_cb(cx, |view, index, window, cx| {
                            view.focus_select_option(index, window, cx)
                        }))
                        .on_select(view_value_cb(
                            cx,
                            move |view, value, window, cx| {
                                view.open_select_id = None;
                                window.focus(&view.select_trigger(&select_id, cx), cx);
                                on_select(view, value, window, cx);
                                cx.notify();
                            },
                        )),
                    ),
            )
        })
}

pub(in crate::chrome::settings) fn render_select_str_dropdown(
    id: &'static str,
    view: &SettingsWindowView,
    tokens: &NetcattyTokens,
    current: &'static str,
    options: &'static [&'static str],
    min_width: f32,
    on_select: impl Fn(&mut SettingsWindowView, &'static str, &mut Window, &mut Context<SettingsWindowView>)
        + 'static,
    cx: &mut Context<SettingsWindowView>,
) -> impl IntoElement {
    let pairs: Vec<(&'static str, &'static str)> = options.iter().map(|&s| (s, s)).collect();
    render_select_dropdown(
        id,
        view,
        tokens,
        current,
        &pairs,
        min_width,
        move |this, val, window, cx| {
            if let Some(&matched) = options.iter().find(|&&opt| opt == val.as_ref()) {
                on_select(this, matched, window, cx);
            }
        },
        cx,
    )
}

pub(in crate::chrome::settings) fn render_outline_button(
    id: impl Into<ElementId>,
    tokens: &NetcattyTokens,
    label: impl Into<SharedString>,
    icon: Option<IconName>,
    on_click: impl Fn(&mut SettingsWindowView, &mut Window, &mut Context<SettingsWindowView>) + 'static,
    cx: &mut Context<SettingsWindowView>,
) -> impl IntoElement {
    let ui = to_ui_tokens(tokens);
    let mut btn = NcButton::new(id, &ui)
        .variant(NcButtonVariant::Outline)
        .size(NcButtonSize::Compact)
        .label(label)
        .on_click(cx.listener(move |this, _, window, cx| {
            on_click(this, window, cx);
            cx.notify();
        }));
    if let Some(ic) = icon {
        btn = btn.icon(ic);
    }
    btn
}

pub(in crate::chrome::settings) fn render_stepper(
    id_prefix: &'static str,
    tokens: &NetcattyTokens,
    display: impl Into<SharedString>,
    on_dec: impl Fn(&mut SettingsWindowView, &mut Window, &mut Context<SettingsWindowView>) + 'static,
    on_inc: impl Fn(&mut SettingsWindowView, &mut Window, &mut Context<SettingsWindowView>) + 'static,
    cx: &mut Context<SettingsWindowView>,
) -> impl IntoElement {
    let ui = to_ui_tokens(tokens);
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .child(
            NcButton::new(SharedString::from(format!("{id_prefix}-dec")), &ui)
                .variant(NcButtonVariant::Outline)
                .size(NcButtonSize::IconXs)
                .icon(IconName::Minus)
                .on_click(cx.listener(move |this, _, window, cx| {
                    on_dec(this, window, cx);
                    cx.notify();
                })),
        )
        .child(
            div()
                .min_w(px(52.0))
                .text_center()
                .font_family(MONO_FONT_FAMILY)
                .text_size(px(12.5))
                .text_color(tokens.foreground)
                .child(display.into()),
        )
        .child(
            NcButton::new(SharedString::from(format!("{id_prefix}-inc")), &ui)
                .variant(NcButtonVariant::Outline)
                .size(NcButtonSize::IconXs)
                .icon(IconName::Plus)
                .on_click(cx.listener(move |this, _, window, cx| {
                    on_inc(this, window, cx);
                    cx.notify();
                })),
        )
}

// ============================================================================
// 1. Application (`01-application.png` 1:1)
// ============================================================================

