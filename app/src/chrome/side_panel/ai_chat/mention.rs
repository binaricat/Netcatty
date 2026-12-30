use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Host {
    pub(crate) id: String,
    pub(crate) label: String,
    pub(crate) hostname: String,
    pub(crate) connected: bool,
    pub(crate) remote_desktop: bool,
}
impl Host {
    fn title(&self) -> &str {
        if self.label.is_empty() {
            &self.hostname
        } else {
            &self.label
        }
    }
    fn two_lines(&self) -> bool {
        !self.label.is_empty() && !self.label.contains(&self.hostname)
    }
}

pub(super) struct Picker {
    pub(super) hosts: Vec<Host>,
    pub(super) active: usize,
    previous_length: usize,
    scroll: ListState,
}
impl Default for Picker {
    fn default() -> Self {
        Self {
            hosts: Vec::new(),
            active: 0,
            previous_length: 0,
            scroll: ListState::new(0, ListAlignment::Top, px(56.)),
        }
    }
}
impl Picker {
    pub(super) fn sync_text(&mut self, text: &str) {
        self.previous_length = text.encode_utf16().count();
    }
    pub(super) fn sync_hosts(&mut self, hosts: &[Host]) {
        if !self
            .hosts
            .iter()
            .map(|h| &h.id)
            .eq(hosts.iter().map(|h| &h.id))
        {
            self.active = 0;
        }
        if self.hosts != hosts {
            self.scroll.reset(hosts.len());
            self.hosts = hosts.to_vec();
        }
    }
}
pub(super) fn open(p: &mut LiveAiPanelRuntime) {
    p.active_popover = (!p.mention.hosts.is_empty()).then_some(ActivePopover::Mention);
    p.mention.active = 0;
    p.mention.scroll.scroll_to_reveal_item(0);
}
pub(super) fn change(p: &mut LiveAiPanelRuntime, text: &str, cx: &mut App) -> bool {
    let len = text.encode_utf16().count();
    let previous = std::mem::replace(&mut p.mention.previous_length, len);
    if len > previous && text.ends_with('@') && !p.mention.hosts.is_empty() {
        open(p);
        cx.refresh_windows();
        return true;
    }
    if p.active_popover == Some(ActivePopover::Mention) && !text.contains('@') {
        p.close_popovers();
        cx.refresh_windows();
    }
    false
}

fn choose(
    index: usize,
    rt: &Arc<Mutex<LiveAiPanelRuntime>>,
    key: &str,
    w: &mut Window,
    cx: &mut App,
) {
        let input_owner = w.window_handle().window_id();
    let Some(host) = rt.lock().mention.hosts.get(index).cloned() else {
        return;
    };
    let current = UiInputRegistry::value(input_owner, key, cx);
    let prefix = current
        .rsplit_once('@')
        .map(|(before, _)| before)
        .unwrap_or(&current);
    let next = format!("{prefix}@{} ", host.title());
    rt.lock().mention.sync_text(&next);
    replace_composer_text(key, &next, w, cx);
    rt.lock().close_popovers();
    cx.refresh_windows();
}

pub(super) fn keydown(
    rt: &Arc<Mutex<LiveAiPanelRuntime>>,
    key: &str,
    action: &str,
    shift: bool,
    w: &mut Window,
    cx: &mut App,
) -> bool {
    let mut p = rt.lock();
    let count = p.mention.hosts.len();
    if p.active_popover != Some(ActivePopover::Mention) || count == 0 {
        return false;
    }
    let i = p.mention.active;
    match action {
        "escape" => p.close_popovers(),
        "down" => p.mention.active = (i + 1) % count,
        "up" => p.mention.active = (i + count - 1) % count,
        "enter" if !shift => {
            drop(p);
            w.prevent_default();
            cx.stop_propagation();
            choose(i, rt, key, w, cx);
            return true;
        }
        _ => return false,
    }
    p.mention.scroll.scroll_to_reveal_item(p.mention.active);
    drop(p);
    w.prevent_default();
    cx.stop_propagation();
    cx.refresh_windows();
    true
}

pub(super) fn render(
    rt: Arc<Mutex<LiveAiPanelRuntime>>,
    key: String,
    t: UiTokens,
    w: &Window,
) -> Option<AnyElement> {
    let (hosts, i, bounds, scroll) = {
        let p = rt.lock();
        (
            p.mention.hosts.clone(),
            p.mention.active,
            p.slash.bounds,
            p.mention.scroll.clone(),
        )
    };
    if hosts.is_empty() {
        return None;
    }
    let room = (w.viewport_size().width - bounds.left() - px(12.))
        .min(bounds.size.width)
        .max(px(1.));
    let shape = |text: &str, size: f32| {
        w.text_system()
            .shape_line(
                text.to_owned().into(),
                px(size),
                &[w.text_style().to_run(text.len())],
                None,
            )
            .width
    };
    let width = hosts
        .iter()
        .fold(px(200.), |width, h| {
            let title_width = shape(h.title(), 12.) + px(40.);
            let subtitle = if h.two_lines() {
                shape(&h.hostname, 10.) + px(40.)
            } else {
                px(0.)
            };
            width.max(title_width).max(subtitle)
        })
        .min(room);
    let height = hosts
        .iter()
        .map(|h| if h.two_lines() { 52. } else { 36. })
        .sum::<f32>()
        .min(272.);
    let items_rt = rt.clone();
    let items = gpui_kit::list(scroll, move |idx, _, _| {
        let h = hosts[idx].clone();
        let row_rt = items_rt.clone();
        let hover_rt = items_rt.clone();
        let key = key.clone();
        let id = h.id.clone();
        let row =
            div()
                .id(SharedString::from(format!("mention-{}", h.id)))
                .debug_selector(move || format!("ai-mention-host-{id}"))
                .w_full()
                .h(px(if h.two_lines() { 52. } else { 36. }))
                .rounded(px(6.))
                .px(px(8.))
                .py(px(4.))
                .flex()
                .flex_col()
                .justify_center()
                .cursor_pointer()
                .when(i == idx, |d| d.bg(t.list_item_active_bg()))
                .when(i != idx, |d| d.hover(move |s| s.bg(t.list_item_hover_bg())))
                .on_hover(move |inside, _, cx| {
                    if *inside {
                        let mut p = hover_rt.lock();
                        if p.mention.active != idx {
                            p.mention.active = idx;
                            cx.refresh_windows();
                        }
                    }
                })
                .on_click(move |_, w, cx| choose(idx, &row_rt, &key, w, cx))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(t.foreground.alpha(0.9))
                        .child(div().size(px(6.)).flex_shrink_0().rounded_full().bg(
                            if h.connected {
                                gpui_kit::rgb(0x22c55e).into()
                            } else {
                                t.muted_foreground.alpha(0.3)
                            },
                        ))
                        .child(div().min_w_0().truncate().child(h.title().to_owned())),
                )
                .when(h.two_lines(), |d| {
                    d.child(
                        div()
                            .pl(px(14.))
                            .truncate()
                            .text_size(px(10.))
                            .line_height(px(15.))
                            .text_color(t.muted_foreground.alpha(0.6))
                            .child(h.hostname),
                    )
                });
        row.into_any_element()
    })
    .h(px(height))
    .w_full();
    let list = div()
        .id("mention-list")
        .debug_selector(|| "ai-mention-list".into())
        .w(width)
        .p(px(4.))
        .child(items);
    let layer = div()
        .id("mention-menu")
        .max_w(room)
        .border_1()
        .border_color(t.border.alpha(0.5))
        .rounded(px(8.))
        .bg(t.popover)
        .shadow_lg()
        .occlude()
        .child(list);
    Some(
        deferred(
            anchored()
                .anchor(Anchor::BottomLeft)
                .position(point(bounds.left(), bounds.top() - px(8.)))
                .snap_to_window_with_margin(px(8.))
                .child(layer),
        )
        .with_priority(netcatty_ui::overlay::Z_POPOVER)
        .into_any_element(),
    )
}
