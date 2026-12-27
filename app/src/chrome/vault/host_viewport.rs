//! Each host collection uses the same scroll viewport, including headers and breadcrumbs.
use gpui_kit::*;
use std::{cell::Cell, rc::Rc};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Pinned,
    Recent,
    Groups,
    Hosts,
    Tree,
}

pub struct HostViewport {
    pub(super) motion: super::grid_motion::GridMotion<String>,
    pub moved_to: Option<(String, uuid::Uuid)>,
    pub scroll: ScrollHandle,
    pub(crate) reveal_new_group: Cell<Option<EntityId>>,
    pub sidebar_hover: crate::chrome::host_tree::hover::HoverCard,
    pub inline_name: Option<(
        super::VaultListItem,
        Entity<gpui_kit::component::input::InputState>,
    )>,
    pub marquee: super::marquee::Marquee,
    pub(super) bounds: [Rc<Cell<(f32, f32)>>; 5],
}
impl Default for HostViewport {
    fn default() -> Self {
        Self {
            motion: Default::default(),
            moved_to: None,
            scroll: ScrollHandle::new(),
            reveal_new_group: Cell::default(),
            sidebar_hover: Default::default(),
            inline_name: None,
            marquee: Default::default(),
            bounds: std::array::from_fn(|_| Rc::new(Cell::new((0., 800.)))),
        }
    }
}

impl HostViewport {
    pub(crate) fn prepare_reorder(&self, cx: &App) {
        self.motion.prepare(cx);
    }

    #[cfg(all(test, feature = "ui-tests"))]
    pub(crate) fn painted_host(&self, id: &str) -> Point<Pixels> {
        self.motion.painted(&format!("main:{id}"))
    }

    // Changing sort modes can move a host between grouped and flat sections.
    pub(super) fn card(
        &self,
        mode: super::VaultViewMode,
        section: &str,
        id: &str,
        child: impl IntoElement,
    ) -> AnyElement {
        if mode == super::VaultViewMode::Grid {
            self.motion.slide(format!("{section}:{id}"), child)
        } else {
            child.into_any_element()
        }
    }

    pub(super) fn move_highlight(&self, path: &str, tokens: &crate::theme::NetcattyTokens) -> Option<Hsla> {
        self.moved_to.as_ref().filter(|(target, _)| target == path)?;
        Some(if tokens.resolved_mode == crate::theme::ResolvedThemeMode::Dark {
            rgba(0xffffff24).into()
        } else {
            rgb(0xdde3ea).into()
        })
    }

    pub fn name_field(
        &self,
        item: &super::VaultListItem,
        tokens: &crate::theme::NetcattyTokens,
    ) -> Option<AnyElement> {
        use gpui_kit::component::input::Input;
        let (_, field) = self
            .inline_name
            .as_ref()
            .filter(|(current, _)| current == item)?;
        let editor = field.clone();
        Some(
            div()
                .id("vault-inline-name")
                .debug_selector(|| "vault-inline-name".into())
                .flex_1()
                .min_w_0()
                .h(px(22.))
                .px(px(4.))
                .rounded(px(3.))
                .border_1()
                .border_color(tokens.primary.alpha(0.5))
                .bg(tokens.background.alpha(0.8))
                .shadow(vec![BoxShadow::new(px(0.), px(0.), tokens.primary.alpha(0.3))
                    .spread_radius(px(1.))])
                .capture_action(move |_: &gpui_kit::component::input::Enter, _, cx| {
                    if editor.read(cx).is_composing() {
                        cx.stop_propagation();
                    }
                })
                .on_click(|_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
                .child(
                    Input::new(field)
                        .appearance(false)
                        .p_0()
                        .h(px(20.))
                        .line_height(px(20.))
                        .text_size(px(14.))
                        .font_weight(FontWeight::MEDIUM),
                )
                .into_any_element(),
        )
    }
    pub fn rows<V: 'static>(
        &self,
        section: Section,
        count: usize,
        overscan: usize,
        height: impl Fn(usize) -> f32,
        gap: f32,
        render: impl FnMut(usize, &mut Context<V>) -> AnyElement,
        cx: &mut Context<V>,
    ) -> Div {
        self.rows_with_editor(section, count, overscan, height, gap, None, render, cx)
    }

    // Unmounting a focused editor triggers blur-save, including in the
    // frame between a scroll request and the virtual list catching up.
    pub(crate) fn rows_with_editor<V: 'static>(
        &self,
        section: Section,
        count: usize,
        overscan: usize,
        height: impl Fn(usize) -> f32,
        gap: f32,
        editor: Option<usize>,
        mut render: impl FnMut(usize, &mut Context<V>) -> AnyElement,
        cx: &mut Context<V>,
    ) -> Div {
        let slot = self.bounds[section as usize].clone();
        let (top, bottom) = slot.get();
        let mut y = 0.;
        let mut offsets = Vec::with_capacity(count);
        for i in 0..count {
            offsets.push(y);
            y += height(i) + gap;
        }
        let total = (y - gap).max(0.);
        let first = offsets
            .partition_point(|v| *v < top)
            .saturating_sub(overscan + 1);
        let end = (offsets.partition_point(|v| *v <= bottom) + overscan).min(count);
        let range = first.min(end)..end;
        let extra = editor.filter(|i| *i < count && !range.contains(i));
        let scroll = self.scroll.clone();
        let owner = cx.entity_id();
        div()
            .relative()
            .w_full()
            .flex_shrink_0()
            .h(px(total))
            .child(
                canvas(
                    move |bounds, w, _| {
                        let view = scroll.bounds();
                        if view.size.height <= px(0.) {
                            return;
                        }
                        let visible = (
                            f32::from(view.origin.y - bounds.origin.y),
                            f32::from(view.bottom() - bounds.origin.y),
                        );
                        if slot.get() != visible {
                            slot.set(visible);
                            w.on_next_frame(move |_, cx| cx.notify(owner));
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .children(range.chain(extra).map(|i| {
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(offsets[i]))
                    .h(px(height(i)))
                    .child(render(i, cx))
            }))
    }
    pub fn cards<V: 'static>(
        &self,
        section: Section,
        count: usize,
        mode: crate::model::VaultViewMode,
        columns: u16,
        mut card: impl FnMut(usize, &mut Context<V>) -> AnyElement,
        cx: &mut Context<V>,
    ) -> Div {
        let grid = mode == crate::model::VaultViewMode::Grid;
        let columns = if grid { columns.max(1) as usize } else { 1 };
        let height = if grid {
            crate::model::VAULT_GRID_CARD_HEIGHT
        } else {
            crate::model::VAULT_LIST_ROW_HEIGHT
        };
        self.rows(
            section,
            count.div_ceil(columns),
            3,
            |_| height,
            if grid { 12. } else { 0. },
            |i, cx| {
                let start = i * columns;
                let children = (start..(start + columns).min(count))
                    .map(|n| card(n, cx))
                    .collect::<Vec<_>>();
                if grid {
                    netcatty_ui::vault::grid_row(children, columns, netcatty_ui::i18n::Messages::current(cx).is_rtl()).into_any_element()
                } else {
                    div().w_full().children(children).into_any_element()
                }
            },
            cx,
        )
    }
}
