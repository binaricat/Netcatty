use super::*;
use gpui_kit::base::{Popover, PopoverState};

pub(crate) fn host_choice(
    id: &'static str,
    height: f32,
    value: String,
    items: Vec<(String, String)>,
    ui: &UiTokens,
    pick: impl Fn(&str, &mut Window, &mut App) + 'static,
) -> HostChoice {
    HostChoice {
        id,
        height,
        value,
        items,
        trigger_title: None,
        label: None,
        disabled: false,
        groups: Vec::new(),
        menu_width: None,
        ui: *ui,
        pick: std::rc::Rc::new(pick),
    }
}

#[derive(IntoElement)]
pub(crate) struct HostChoice {
    id: &'static str,
    height: f32,
    value: String,
    items: Vec<(String, String)>,
    trigger_title: Option<String>,
    label: Option<(&'static str, &'static str)>,
    disabled: bool,
    groups: Vec<(usize, SharedString)>,
    menu_width: Option<f32>,
    ui: UiTokens,
    pick: std::rc::Rc<dyn Fn(&str, &mut Window, &mut App)>,
}

impl HostChoice {
    pub(crate) fn labelled(mut self, id: &'static str, message: &'static str) -> Self {
        self.label = Some((id, message));
        self
    }

    pub(crate) fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub(crate) fn menu_width(mut self, width: f32) -> Self {
        self.menu_width = Some(width);
        self
    }

    pub(crate) fn grouped(mut self, groups: Vec<(usize, SharedString)>) -> Self {
        self.groups = groups;
        self
    }

    pub(super) fn trigger_title(mut self, title: Option<String>) -> Self {
        self.trigger_title = title;
        self
    }
}

impl RenderOnce for HostChoice {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self { id, height, value, items, trigger_title, label, disabled, groups, menu_width, ui, pick: handle } = self;
        let proxy_select = matches!(id, "proxies-kind-select" | "proxy-identity-select"
            | "host-proxy-source" | "host-proxy-type" | "host-proxy-credentials");
        // HostDetailsAdvancedSections uses h-8 w-36 text-xs for these three selectors.
        let compact = matches!(id, "host-os-selection" | "host-external-editor" | "host-aside-backspace-mode");
        let settings_select = proxy_select || matches!(id, "gen-algo" | "gen-size");
        let title = trigger_title.unwrap_or_else(|| items
            .iter()
            .find(|(key, _)| key == &value)
            .map(|(_, label)| label.clone())
            .unwrap_or_default());
        // Dispatch the same confirmation as Space on the trigger. The label
        // stays outside the popover anchor and adds no extra tab stop.
        let messages = crate::chrome::i18n::Messages::current(cx);
        let labelled = |control: AnyElement, focus: Option<FocusHandle>| {
            let Some((label_id, message)) = label else { return control };
            let text = messages.text(message);
            div().debug_selector(move || message.into())
                .w_full().flex_none().flex().flex_col()
                .child(div().flex().items_center().h(px(24.)).text_size(px(14.))
                    .line_height(px(20.)).font_weight(FontWeight::MEDIUM).text_color(ui.foreground)
                    .child(div().id(label_id).debug_selector(move || label_id.into())
                        .when_some(focus, |el, target| el.on_click(move |_, window, cx| {
                            target.focus(window, cx);
                            target.dispatch_action(&gpui_kit::base::actions::Confirm { secondary: false }, window, cx);
                        }))
                        .child(text)))
                .child(control).into_any_element()
        };
        // A mouse blocker cannot remove a popover trigger from the tab order.
        if disabled {
            return labelled(netcatty_ui::prelude::NcSelectTrigger::new(id, title, &ui)
                .h(height).disabled(true).into_any_element(), None);
        }
        let selected = items.iter().position(|(key, _)| key == &value).unwrap_or(0);
        let (list_focus, scroll) = window.use_keyed_state(
            (ElementId::from(id), "list-focus"), cx,
            |_, cx| (cx.focus_handle(), ScrollHandle::new()),
        ).read(cx).clone();
        let trigger_focus = window.use_keyed_state(
            (ElementId::from(id), "trigger-focus"), cx,
            |_, cx| cx.focus_handle().tab_stop(true),
        ).read(cx).clone();
        let options: Vec<_> = items.iter().map(|(key, _)| {
            let key = SharedString::from(format!("{id}-option-focus-{key}"));
            window.use_keyed_state(key, cx, |_, cx| cx.focus_handle()).read(cx).clone()
        }).collect();
        // The popover tracks its own panel for dismissal. Its initial focus is the
        // selected option, which also receives the list's bounded keyboard navigation.
        let label_target = trigger_focus.clone();
        let control = Popover::new(id)
            .track_focus(options.get(selected).unwrap_or(&list_focus))
            .trigger_with(move |open, window, _| {
                div()
                    .id(SharedString::from(format!("{id}-trigger")))
                    .debug_selector(move || id.into())
                    .track_focus(&trigger_focus)
                    .tab_index(0)
                    .role(Role::ComboBox).aria_label(title.clone()).aria_expanded(open)
                    .h(px(height))
                    .w_full()
                    .px(px(if compact { 10. } else { 12. }))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(if compact { 2. } else { 8. }))
                    .cursor_pointer()
                    .border_1()
                    .border_color(if open && (!settings_select || window.last_input_was_keyboard()) { ui.ring } else { ui.input })
                    .rounded(px(6.))
                    .bg(ui.background)
                    .text_size(px(if compact { 12. } else { 14. }))
                    .child(div().min_w_0().truncate().child(title))
                    .child(
                        Icon::new(IconName::ChevronDown)
                            .size(px(if compact { 14. } else { 16. }))
                            .text_color(ui.foreground.alpha(0.5)),
                    )
                    .into_any_element()
            })
            .content(move |_, window, cx| {
                let owner = cx.weak_entity();
                let nav = window.use_keyed_state(
                    SharedString::from(format!("{id}-navigation-{value}")),
                    cx,
                    |_, _| selected,
                );
                let active = *nav.read(cx);
                let handle = handle.clone();
                let focus_options = options.clone();
                let focus_scroll = scroll.clone();
                let activate = move |idx: usize, window: &mut Window, cx: &mut App| {
                    if let Some(option) = focus_options.get(idx) {
                        focus_scroll.scroll_to_item(idx);
                        option.focus(window, cx);
                    }
                    nav.update(cx, |n, cx| {
                        *n = idx;
                        cx.notify();
                    });
                    cx.refresh_windows();
                };
                let previous = settings_select.then(|| value.clone());
                let menu = NcSelectPopover::new(
                    SharedString::from(format!("{id}-list")),
                    items
                        .iter()
                        .map(|(v, l)| NcSelectOption::new(v.clone(), l.clone()))
                        .collect(),
                    &ui,
                )
                .min_w(menu_width.unwrap_or(128.))
                .group_headers(groups.clone())
                .inside_popover(list_focus.clone())
                .option_focus(options.clone(), scroll.clone())
                .active_index(Some(active))
                .on_active_change(activate.clone())
                .selected(value.clone())
                .on_select(move |v, w, cx| {
                    let _ = owner.update(cx, |pop: &mut PopoverState, cx| pop.dismiss(w, cx));
                    // Like Radix, keep dependent drafts (proxy credentials,
                    // key size) intact when the active value is selected again.
                    if previous.as_deref() != Some(v.as_ref()) {
                        handle(v.as_ref(), w, cx);
                    }
                });
                let menu = if settings_select { menu.settings_style() } else { menu };
                if !settings_select && !matches!(id, KEY_GROUP_ENCODING | KEY_GROUP_WEIGHT | "host-telnet-encoding") {
                    return menu.into_any_element();
                }
                // Match text in the open list. Only Enter or a click commits a choice.
                let query = window.use_keyed_state(
                    (ElementId::from(id), "typeahead"), cx,
                    |_, _| (std::time::Instant::now(), String::new()),
                );
                let labels = items.iter().map(|(_, label)| label.to_lowercase()).collect::<Vec<_>>();
                div().when(settings_select, |d| d.pt(px(4.))).child(menu).on_key_down(move |ev, w, cx| {
                    let mods = ev.keystroke.modifiers;
                    let key = ev.keystroke.key.as_str();
                    if mods.control || mods.platform || mods.alt || key.chars().count() != 1 {
                        return;
                    }
                    cx.stop_propagation();
                    w.prevent_default();
                    let index = query.update(cx, |(last, prefix), _| {
                        if last.elapsed().as_millis() > 1000 { prefix.clear(); }
                        *last = std::time::Instant::now();
                        prefix.push_str(&key.to_lowercase());
                        let find = |q: &str| {
                            if settings_select && q.chars().count() == 1 {
                                (1..=labels.len()).map(|step| (active + step) % labels.len())
                                    .find(|idx| labels[*idx].starts_with(q))
                            } else {
                                labels.iter().position(|v| v.starts_with(q))
                            }
                        };
                        if let Some(index) = find(prefix) { return Some(index); }
                        *prefix = key.to_lowercase();
                        find(prefix)
                    });
                    if let Some(idx) = index { activate(idx, w, cx); }
                }).into_any_element()
            }).into_any_element();
        labelled(control, Some(label_target))
    }
}

/// Electron's TerminalEncodingSelect preserves imported charsets until the user
/// selects a supported encoding or clears the host override.
pub(super) fn terminal_encoding(input_owner: gpui_kit::WindowId,
    value: Option<&str>,
    inherited: Option<&str>,
    ui: &UiTokens,
    messages: netcatty_ui::i18n::Messages,
) -> impl IntoElement {
    encoding_choice("host-telnet-encoding", value, inherited, ui, messages, move |chosen, _, cx| {
        HostAsideInteractiveState::update(input_owner, cx, |s| {
            s.charset = (!chosen.is_empty()).then(|| chosen.to_owned())
        });
    })
}

pub(super) fn group_encoding(
    owner: WindowId,
    draft: &HostAsideInteractiveState,
    ui: &UiTokens,
    cx: &App,
) -> impl IntoElement {
    let selected = UiInputRegistry::value(owner, KEY_GROUP_ENCODING, cx);
    encoding_choice(
        KEY_GROUP_ENCODING,
        Some(&selected),
        draft.group_protocols.inherited.charset.as_deref(),
        ui,
        netcatty_ui::i18n::Messages::current(cx),
        |chosen, w, cx| {
            UiInputRegistry::set_value(KEY_GROUP_ENCODING, chosen, w, cx);
            w.refresh();
        },
    )
}

fn encoding_choice(
    id: &'static str,
    value: Option<&str>,
    inherited: Option<&str>,
    ui: &UiTokens,
    messages: netcatty_ui::i18n::Messages,
    pick: impl Fn(&str, &mut Window, &mut App) + 'static,
) -> HostChoice {
    use netcatty_terminal::chrome::TERMINAL_ENCODING_CHOICES;
    let canonical = |raw: &str| -> String {
        let raw = raw.trim();
        TERMINAL_ENCODING_CHOICES
            .iter()
            .find(|(_, label)| label.eq_ignore_ascii_case(raw))
            .map(|(_, label)| *label)
            .unwrap_or(if raw.is_empty() { "UTF-8" } else { raw })
            .to_owned()
    };
    let value = value.filter(|v| !v.is_empty());
    let inherited = inherited.filter(|v| !v.is_empty());
    let effective = canonical(value.or(inherited).unwrap_or("UTF-8"));
    let fallback = if let Some(inherited) = inherited {
        format!(
            "{} ({})",
            messages.text("vault.groups.details.inherited"),
            canonical(inherited)
        )
    } else if value.is_some() {
        format!("{} (UTF-8)", messages.text("common.reset"))
    } else {
        "UTF-8".into()
    };
    let mut options = vec![(String::new(), fallback)];
    if !TERMINAL_ENCODING_CHOICES
        .iter()
        .any(|(_, label)| *label == effective)
    {
        options.push((effective.clone(), effective));
    }
    options.extend(
        TERMINAL_ENCODING_CHOICES
            .iter()
            .map(|(_, label)| (label.to_string(), label.to_string())),
    );
    host_choice(id, 40., value.map(canonical).unwrap_or_default(), options, ui, pick)
}

/// The chevron opens a menu; reselecting the current mode just dismisses it.
pub(crate) fn view_mode_menu(
    id: &'static str,
    list: bool,
    ui: &UiTokens,
    toggle: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    use gpui_kit::Anchor;
    let ui = *ui;
    let toggle = std::rc::Rc::new(toggle);
    Popover::new(id)
        .anchor(Anchor::TopRight)
        .offset(px(4.))
        .trigger_with(move |_,_,_| {
            div().id(SharedString::from(format!("{id}-trigger")))
                .debug_selector(move ||id.into())
                .role(Role::Button)
                .size(px(40.)).flex().items_center().justify_center().gap(px(2.))
                .rounded(px(6.)).cursor_pointer().text_color(ui.muted_foreground)
                .hover(move |s|s.bg(ui.secondary).text_color(ui.foreground))
                .child(Icon::new(if list {IconName::List} else {IconName::LayoutGrid}).size(px(16.)))
                .child(Icon::new(IconName::ChevronDown).size(px(10.))).into_any_element()
        })
        .content(move |_,_,cx| {
            let owner=cx.weak_entity();
            let m=crate::chrome::i18n::Messages::current(cx);
            div().w(px(128.)).p(px(4.)).rounded(px(6.))
                .bg(ui.popover).border_1().border_color(ui.border.alpha(0.6)).shadow(ui.shadow_md())
                .flex().flex_col()
                .children([(false,"grid",IconName::LayoutGrid,"vault.view.grid"),(true,"list",IconName::List,"vault.view.list")].into_iter().map(|(value,key,icon,label)|{
                    let owner=owner.clone();
                    let toggle=toggle.clone();
                    let selector=format!("{id}-{key}");
                    div().id(SharedString::from(selector.clone())).debug_selector(move ||selector)
                        .role(Role::Button).aria_label(m.text(label))
                        .h(px(36.)).w_full().px(px(16.)).gap(px(8.)).flex().items_center()
                        .rounded(px(RADIUS_MD)).cursor_pointer().text_size(px(14.)).font_weight(FontWeight::MEDIUM)
                        .text_color(ui.popover_foreground).when(value==list,|el|el.bg(ui.secondary))
                        .hover(move|s|s.bg(ui.secondary))
                        .on_click(move|_,w,cx|{
                            let _=owner.update(cx,|p:&mut PopoverState,cx|p.dismiss(w,cx));
                            if list!=value {toggle(w,cx);}
                        })
                        .child(Icon::new(icon).size(px(14.))).child(m.text(label))
                }))
        })
}
