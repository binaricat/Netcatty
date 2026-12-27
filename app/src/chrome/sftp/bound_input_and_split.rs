mod zoom;
use super::*;

pub(super) type ChangeCallback = Rc<dyn Fn(String, &mut Window, &mut App) + 'static>;
pub(super) type EnterCallback = Rc<dyn Fn(String, &mut Window, &mut App) + 'static>;

gpui_kit::actions!(sftp_input, [DismissSftpInputOverlay]);

pub(super) struct SftpInputDismissBinding;
impl Global for SftpInputDismissBinding {}

pub(super) fn register_input_dismiss_binding(cx: &mut App) {
    if !cx.has_global::<SftpInputDismissBinding>() {
        cx.bind_keys([KeyBinding::new(
            "escape",
            DismissSftpInputOverlay,
            Some("SftpDismissible > Input"),
        )]);
        cx.set_global(SftpInputDismissBinding);
    }
}

pub(super) struct SftpInputBinding {
    pub(super) entity_id: EntityId,
    pub(super) mount: Option<EntityId>,
    pub(super) generation: Option<uuid::Uuid>,
    filter_directory: Option<state::FilterDirectory>,
    pub(super) _subscription: Subscription,
    pub(super) last_value: String,
    pub(super) on_change: Rc<std::cell::RefCell<ChangeCallback>>,
    pub(super) on_enter: Rc<std::cell::RefCell<Option<EnterCallback>>>,
    pub(super) on_blur: Rc<std::cell::RefCell<Option<EnterCallback>>>,
}

#[derive(Default)]
pub(super) struct SftpInputBindings {
    pub(super) bindings: HashMap<String, SftpInputBinding>,
}

/// Real editable `NcInput` backed by `UiInputRegistry::ensure` with live
/// `InputEvent::Change` and `InputEvent::PressEnter` subscriptions.
#[derive(IntoElement)]
pub(in crate::chrome::sftp) struct SftpBoundInput {
    pub(super) key: String,
    pub(super) value: String,
    pub(super) placeholder: String,
    pub(super) tokens: UiTokens,
    pub(super) size: NcInputSize,
    height: Option<Pixels>,
    pub(super) leading_icon: Option<IconName>,
    pub(super) monospace: bool,
    pub(super) error: bool,
    pub(super) cleanable: bool,
    pub(super) borderless: bool,
    pub(super) auto_focus: bool,
    pub(super) select_all: bool,
    pub(super) generation: Option<uuid::Uuid>,
    filter_directory: Option<state::FilterDirectory>,
    pub(super) disabled: bool,
    pub(super) on_change: ChangeCallback,
    pub(super) on_enter: Option<EnterCallback>,
    pub(super) on_blur: Option<EnterCallback>,
}

impl SftpBoundInput {
    pub(in crate::chrome::sftp) fn new<V: 'static>(
        key: impl Into<String>,
        value: impl Into<String>,
        placeholder: impl Into<String>,
        tokens: &UiTokens,
        cx: &Context<V>,
        on_change: impl Fn(&mut V, String, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        let weak = cx.weak_entity();
        let cb: ChangeCallback = Rc::new(move |val, window, cx| {
            let _ = weak.update(cx, |view, cx| {
                on_change(view, val, window, cx);
            });
        });
        Self {
            key: key.into(),
            value: value.into(),
            placeholder: placeholder.into(),
            tokens: *tokens,
            size: NcInputSize::Compact,
            height: None,
            leading_icon: None,
            monospace: false,
            error: false,
            cleanable: false,
            borderless: false,
            auto_focus: false,
            select_all: false,
            generation: None,
            filter_directory: None,
            disabled: false,
            on_change: cb,
            on_enter: None,
            on_blur: None,
        }
    }

    pub(in crate::chrome::sftp) fn height(mut self, height: Pixels) -> Self {
        self.height = Some(height);
        self
    }

    pub(in crate::chrome::sftp) fn size(mut self, size: NcInputSize) -> Self {
        self.size = size;
        self
    }

    pub(in crate::chrome::sftp) fn leading_icon(mut self, icon: IconName) -> Self {
        self.leading_icon = Some(icon);
        self
    }

    pub(in crate::chrome::sftp) fn monospace(mut self, monospace: bool) -> Self {
        self.monospace = monospace;
        self
    }

    pub(in crate::chrome::sftp) fn error(mut self, error: bool) -> Self {
        self.error = error;
        self
    }

    pub(in crate::chrome::sftp) fn cleanable(mut self, cleanable: bool) -> Self {
        self.cleanable = cleanable;
        self
    }

    pub(in crate::chrome::sftp) fn borderless(mut self, borderless: bool) -> Self {
        self.borderless = borderless;
        self
    }

    pub(in crate::chrome::sftp) fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub(in crate::chrome::sftp) fn select_on_open(mut self, generation: uuid::Uuid) -> Self {
        self.generation = Some(generation);
        self.select_all = true;
        self
    }

    pub(in crate::chrome::sftp) fn filter_directory(mut self, directory: state::FilterDirectory) -> Self {
        self.filter_directory = Some(directory);
        self
    }

    pub(in crate::chrome::sftp) fn focus_request(mut self, generation: Option<uuid::Uuid>) -> Self {
        self.generation = generation;
        self.auto_focus = generation.is_some();
        self
    }

    pub(in crate::chrome::sftp) fn auto_focus(mut self, auto_focus: bool) -> Self {
        self.auto_focus = auto_focus;
        self
    }

    pub(in crate::chrome::sftp) fn on_enter<V: 'static>(
        mut self,
        cx: &Context<V>,
        handler: impl Fn(&mut V, String, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        let weak = cx.weak_entity();
        self.on_enter = Some(Rc::new(move |val, window, cx| {
            let _ = weak.update(cx, |view, cx| {
                handler(view, val, window, cx);
            });
        }));
        self
    }

    pub(in crate::chrome::sftp) fn on_blur<V: 'static>(
        mut self,
        cx: &Context<V>,
        handler: impl Fn(&mut V, String, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        let weak = cx.weak_entity();
        self.on_blur = Some(Rc::new(move |val, window, cx| {
            let _ = weak.update(cx, |view, cx| {
                handler(view, val, window, cx);
            });
        }));
        self
    }
}

impl RenderOnce for SftpBoundInput {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let owner = window.window_handle().window_id();
        let mount = (self.auto_focus || self.filter_directory.is_some()).then(|| {
            window.use_keyed_state(SharedString::from(format!("sftp-input-mount-{}", self.key)), cx, |_, _| ())
                .entity_id()
        });

        // Reusing the side's input would let a composition commit or undo
        // from a former directory change the next directory's filter.
        let prior = WindowState::<SftpInputBindings>::get(owner, cx)
            .and_then(|state| state.bindings.get(&self.key));
        // A replacement query can also supersede marked text without a path
        // change. Detach the old input handler so a delayed native commit
        // cannot overwrite that query, even if refocus happens in this frame.
        let replaced_filter = self.filter_directory.is_some() && prior.is_some_and(|old| {
            old.filter_directory != self.filter_directory
                || old.mount != mount
                || (old.last_value != self.value && UiInputRegistry::input(owner, &self.key, cx)
                    .is_some_and(|input| input.read(cx).is_composing()))
        });
        let take_focus = self.auto_focus && (!replaced_filter
            || prior.is_some_and(|old| old.mount != mount || old.generation != self.generation)
            || UiInputRegistry::input(owner, &self.key, cx)
                .is_some_and(|old| old.focus_handle(cx).is_focused(window)));
        // Reopening the same basename must not inherit the old selection,
        // undo history or pending IME commit. A retry keeps its request ID.
        let bookmark_rename = self.key.starts_with("sftp.bookmark.");
        let new_entry_request = (bookmark_rename
            || matches!(self.key.as_str(), "sftp.modal.rename" | "sftp.modal.new_entry"))
            && prior.is_some_and(|old| old.generation != self.generation);
        if replaced_filter || new_entry_request {
            UiInputRegistry::remove_inputs(owner, [self.key.clone()], cx);
        }
        let entity = UiInputRegistry::ensure(
            &self.key,
            &self.value,
            &self.placeholder,
            window,
            cx,
        );
        let entity_id = entity.entity_id();
        let needs_subscribe = WindowState::<SftpInputBindings>::get(owner, cx)
            .and_then(|state| state.bindings.get(&self.key))
            .is_none_or(|b| b.entity_id != entity_id || b.mount != mount || b.generation != self.generation);

        if needs_subscribe {
            // A second search shortcut in the same filter only requests focus.
            // Do not replace a live IME draft with the last committed query.
            let keep_draft = self.filter_directory.is_some()
                && !replaced_filter
                && entity.read(cx).is_composing();
            let placeholder = self.placeholder.clone();
            entity.update(cx, |input, cx| input.set_placeholder(placeholder, window, cx));
            let change_slot = Rc::new(std::cell::RefCell::new(self.on_change));
            let enter_slot = Rc::new(std::cell::RefCell::new(self.on_enter));
            let change_slot_sub = Rc::clone(&change_slot);
            let enter_slot_sub = Rc::clone(&enter_slot);
            let blur_slot = Rc::new(std::cell::RefCell::new(self.on_blur.clone()));
            let blur_slot_sub = Rc::clone(&blur_slot);
            let key_sub = self.key.clone();
            let filter = self.filter_directory.is_some();

            let subscription =
                window.subscribe(&entity, cx, move |input, event: &InputEvent, window, cx| {
                    match event {
                        InputEvent::Change => {
                            if filter && input.read(cx).is_composing() {
                                return;
                            }
                            let val = input.read(cx).value().to_string();
                            if let Some(binding) = WindowState::<SftpInputBindings>::get_existing_mut(owner, cx)
                                .and_then(|state| state.bindings.get_mut(&key_sub))
                            {
                                binding.last_value = val.clone();
                            }
                            let cb = Rc::clone(&change_slot_sub.borrow());
                            cb(val, window, cx);
                        }
                        InputEvent::PressEnter { .. } => {
                            if bookmark_rename && input.read(cx).is_composing() {
                                return;
                            }
                            let maybe_cb = enter_slot_sub.borrow().clone();
                            if let Some(cb) = maybe_cb {
                                let val = input.read(cx).value().to_string();
                                cb(val, window, cx);
                            }
                        }
                        InputEvent::Blur => {
                            if let Some(cb) = blur_slot_sub.borrow().clone() {
                                cb(input.read(cx).value().to_string(), window, cx);
                            }
                        }
                        _ => {}
                    }
                });

            WindowState::<SftpInputBindings>::get_mut(owner, cx).bindings.insert(
                self.key.clone(),
                SftpInputBinding {
                    entity_id,
                    mount,
                    generation: self.generation,
                    filter_directory: self.filter_directory,
                    _subscription: subscription,
                    last_value: self.value.clone(),
                    on_change: change_slot,
                    on_enter: enter_slot,
                    on_blur: blur_slot,
                },
            );

            if !keep_draft && entity.read(cx).value().as_ref() != self.value.as_str() {
                let desired = self.value.clone();
                entity.update(cx, |s, cx| s.set_value(desired, window, cx));
            }
            if take_focus {
                entity.update(cx, |s, cx| {
                    s.focus(window, cx);
                    if self.select_all {
                        s.select_all(window, cx);
                    }
                });
            }
        } else {
            let mut should_sync_value = false;
            if let Some(binding) = WindowState::<SftpInputBindings>::get_existing_mut(owner, cx)
                .and_then(|state| state.bindings.get_mut(&self.key))
            {
                *binding.on_change.borrow_mut() = self.on_change;
                *binding.on_enter.borrow_mut() = self.on_enter;
                *binding.on_blur.borrow_mut() = self.on_blur;
                if binding.last_value != self.value {
                    binding.last_value = self.value.clone();
                    should_sync_value = true;
                }
            }
            if should_sync_value && entity.read(cx).value().as_ref() != self.value.as_str() {
                let desired = self.value.clone();
                entity.update(cx, |s, cx| s.set_value(desired, window, cx));
            }
        }

        let mut input = NcInput::new(&entity, &self.tokens)
            .size(self.size)
            .monospace(self.monospace)
            .error(self.error)
            .cleanable(self.cleanable)
            .borderless(self.borderless)
            .disabled(self.disabled);
        if let Some(height) = self.height {
            input = input.height(height);
        }
        if let Some(icon) = self.leading_icon {
            input = input.leading_icon(icon);
        }
        input
    }
}

// ---------------------------------------------------------------------------
// Live bounds tracking for root-window-captured `ResizeLayoutGlobal` drags
// ---------------------------------------------------------------------------

#[derive(Clone, Default)]
pub(super) struct SftpSplitBounds(Rc<Cell<Bounds<Pixels>>>);

pub(super) fn sftp_split_bounds(owner: WindowId, cx: &mut App) -> Rc<Cell<Bounds<Pixels>>> {
    Rc::clone(&WindowState::<SftpSplitBounds>::get_mut(owner, cx).0)
}

/// Pure helper mapping pointer X inside split bounds to a clamped `[0.25, 0.75]` split ratio.
#[allow(dead_code)]
pub fn compute_split_ratio_from_pointer(
    pointer_x: f32,
    bounds_origin_x: f32,
    bounds_width: f32,
) -> Option<f32> {
    if !pointer_x.is_finite()
        || !bounds_origin_x.is_finite()
        || !bounds_width.is_finite()
        || bounds_width <= 40.0
    {
        return None;
    }
    Some(((pointer_x - bounds_origin_x) / bounds_width).clamp(0.25, 0.75))
}

#[derive(IntoElement)]
struct MagnificationHint {
    side: SftpPaneSide,
    tokens: NetcattyTokens,
}

impl RenderOnce for MagnificationHint {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // Tie the timer to the mounted side so unrelated transfer updates cannot
        // extend the hint, and an old timer cannot hide a newly magnified pane.
        let key = if self.side == SftpPaneSide::Right { "sftp-zoom-right" } else { "sftp-zoom-left" };
        let visible = window.use_keyed_state(key, cx, |window, cx| {
            let owner = window.window_handle();
            let timer = cx.background_executor().timer(std::time::Duration::from_millis(1800));
            cx.spawn(async move |weak, cx| {
                timer.await;
                let _ = owner.update(cx, |_, window, cx| {
                    if weak.update(cx, |visible, _| *visible = false).is_ok() {
                        window.refresh();
                    }
                });
            }).detach();
            true
        });
        if !*visible.read(cx) {
            return div().absolute().into_any_element();
        }
        let m = netcatty_ui::i18n::Messages::current(cx);
        let mut label = format!("{}: {}", m.text("terminal.paneMagnification.hint"), m.text("terminal.layer.sftp"));
        if let Some(shortcut) = cx.try_global::<netcatty_terminal::workspace::PaneZoomShortcut>()
            .filter(|s| !s.0.is_empty() && s.0 != "Disabled")
        {
            label.push_str(" · ");
            label.push_str(&shortcut.0);
        }
        div().debug_selector(|| "sftp-magnification-hint".into())
            .absolute().bottom(px(16.)).right(px(16.)).rounded(px(4.)).border_1()
            .border_color(self.tokens.border.alpha(0.7)).bg(self.tokens.background.alpha(0.9)).shadow_sm()
            .px(px(8.)).py(px(4.)).text_size(px(10.)).line_height(px(15.))
            .text_color(self.tokens.muted_foreground).child(label)
            .with_animation(
                if self.side == SftpPaneSide::Right { "sftp-fade-right" } else { "sftp-fade-left" },
                Animation::new(std::time::Duration::from_millis(150)),
                |hint, phase| hint.opacity(phase),
            )
            .into_any_element()
    }
}

// Keep one subscription per mounted side. A child can acquire focus without
// a mouse press (Tab, Shift-Tab or a programmatic input focus request).
fn pane_focus_scope<V: 'static>(
    window: &mut Window,
    side: SftpPaneSide,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> FocusHandle {
    let owner = cx.weak_entity();
    let key = if side == SftpPaneSide::Left { "sftp-left-scope" } else { "sftp-right-scope" };
    let scope = window.use_keyed_state(key, cx, |window, cx| {
        let handle = cx.focus_handle();
        let watch = window.on_focus_in(&handle, cx, move |window, cx| {
            let _ = owner.update(cx, |view, cx| {
                on_action(view, SftpAction::FocusPane(side), window, cx);
            });
        });
        (handle, watch)
    });
    scope.read(cx).0.clone()
}

/// Render the full dual-pane SFTP workspace view.
pub fn render_sftp_view<V: 'static>(
    window: &mut Window,
    tokens: &NetcattyTokens,
    state: &SftpWorkspaceState,
    loading_editor: Option<SftpPaneSide>,
    available_hosts: &[HostEntry],
    connected_hosts: &[connected_hosts::SftpConnectedHostEntry],
    editor_label: &'static str,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let ui_tokens = to_ui_tokens(tokens);
    let split_bounds = sftp_split_bounds(window.window_handle().window_id(), cx);
    let resize_snap = ResizeLayoutGlobal::snapshot(window.window_handle().window_id(), cx);
    let split_is_dragging = resize_snap
        .active_drag
        .is_some_and(|d| d.target == ResizeTarget::SftpSplit);
    // SftpView uses the split surface's clientWidth. Use the viewport only
    // before the first layout, then follow the measured surface in this window.
    let measured = split_bounds.get().size.width;
    let width = if measured > px(0.) { measured } else { window.viewport_size().width };
    let stacked = width < px(1024.);
    let left_ratio = if stacked {
        0.5
    } else if split_is_dragging {
        resize_snap.dims.sftp_split_ratio
    } else {
        state.split_ratio
    }
    .clamp(SFTP_SPLIT_MIN_RATIO, SFTP_SPLIT_MAX_RATIO);
    let right_ratio = 1.0 - left_ratio;
    let narrow = |ratio: f32| (if stacked { width } else { width * ratio }) < px(400.);
    let on_workspace_esc = on_action.clone();
    let on_workspace_outside_click = on_action.clone();
    let has_active_popover = state.active_popover.is_some();
    let has_active_modal = state.visible_modal().is_some();
    let split_bounds_canvas = Rc::clone(&split_bounds);
    let moving = zoom::frame(state.magnified_side, window, cx);
    let left_focus = pane_focus_scope(window, SftpPaneSide::Left, on_action.clone(), cx);
    let right_focus = pane_focus_scope(window, SftpPaneSide::Right, on_action.clone(), cx);

    div()
        .id("sftp-workspace-view")
        .relative()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .w_full()
        .h_full()
        .bg(tokens.background)
        .text_color(tokens.foreground)
        .flex()
        .flex_col()
        .overflow_hidden()
        .when(has_active_popover, |el| {
            el.on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, _, window, cx| {
                    on_workspace_outside_click(view, SftpAction::ClosePopover, window, cx);
                }),
            )
        })
        .on_key_down(cx.listener(move |view, ev: &KeyDownEvent, window, cx| {
            if ev.keystroke.key == "escape" {
                if has_active_popover {
                    cx.stop_propagation();
                    on_workspace_esc(view, SftpAction::ClosePopover, window, cx);
                } else if has_active_modal {
                    cx.stop_propagation();
                    on_workspace_esc(view, SftpAction::CloseModal, window, cx);
                }
            }
        }))
        // 1. Dual-pane split surface
        .child(
            div()
                .id("sftp-main-split")
                .relative()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .w_full()
                .border_t_1()
                .border_color(tokens.border.alpha(0.70))
                .flex()
                .when(stacked, |split| split.flex_col())
                .when(!stacked, |split| split.flex_row())
                .overflow_hidden()
                .child(
                    canvas(
                        move |bounds, window, _| {
                            split_bounds_canvas.set(bounds);
                            if bounds.size.width != width {
                                window.refresh();
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
                // Occlusion only blocks pointer events. Keep the covered pane's
                // model and frame, but omit its controls from GPUI's tab order.
                // Left Pane slot
                .child({
                    let mut wrapper = div()
                        .id("sftp-left-pane-slot")
                        .min_w_0()
                        .min_h_0()
                        .when(stacked, |slot| slot.w_full())
                        .when(!stacked, |slot| slot.h_full())
                        .flex()
                        .flex_basis(relative(left_ratio))
                        .flex_shrink_0()
                        .overflow_hidden();
                    if state.magnified_side.is_none() && moving.map(|m| m.0) != Some(SftpPaneSide::Left) {
                        wrapper = wrapper.track_focus(&left_focus).child(render_sftp_pane(
                            tokens,
                            state,
                            SftpPaneSide::Left,
                            loading_editor == Some(SftpPaneSide::Left),
                            narrow(left_ratio),
                            available_hosts,
                            connected_hosts,
                            editor_label,
                            on_action.clone(),
                            cx,
                        ));
                    } else if !state.pane(SftpPaneSide::Left).tabs.is_empty() {
                        wrapper = wrapper.child(div().w_full().h(px(state::SFTP_TAB_BAR_HEIGHT))
                            .bg(tokens.secondary.alpha(0.30)));
                    }
                    wrapper
                })
                // Right Pane slot
                .child({
                    let mut wrapper = div()
                        .id("sftp-right-pane-slot")
                        .min_w_0()
                        .min_h_0()
                        .when(stacked, |slot| slot.w_full())
                        .when(!stacked, |slot| slot.h_full())
                        .flex()
                        .flex_basis(relative(right_ratio))
                        .flex_1()
                        .overflow_hidden();
                    if state.magnified_side.is_none() && moving.map(|m| m.0) != Some(SftpPaneSide::Right) {
                        wrapper = wrapper.track_focus(&right_focus).child(render_sftp_pane(
                            tokens,
                            state,
                            SftpPaneSide::Right,
                            loading_editor == Some(SftpPaneSide::Right),
                            narrow(right_ratio),
                            available_hosts,
                            connected_hosts,
                            editor_label,
                            on_action.clone(),
                            cx,
                        ));
                    } else if !state.pane(SftpPaneSide::Right).tabs.is_empty() {
                        wrapper = wrapper.child(div().w_full().h(px(state::SFTP_TAB_BAR_HEIGHT))
                            .bg(tokens.secondary.alpha(0.30)));
                    }
                    wrapper
                })
                // A narrow surface always uses equal heights. The wide split
                // keeps its previous ratio, with no horizontal drag target here.
                .when(!stacked && moving.is_none(), |split| {
                    split.child(render_split_divider(
                        tokens,
                        left_ratio,
                        split_is_dragging,
                        Rc::clone(&split_bounds),
                        on_action.clone(),
                        cx,
                    ))
                })
                // Floating magnification backdrop + inset 12px magnified pane (`SftpView.tsx:313-326,634-645`)
                .when(state.magnified_side.is_some(), |this| {
                    this.child(
                        div()
                            .id("sftp-magnify-backdrop")
                            .absolute()
                            .inset_0()
                            .bg(tokens.background.alpha(0.55))
                            .occlude(),
                    )
                })
                .when_some(moving, |this, (side, amount)| {
                    this.child(
                        div()
                            .id("sftp-magnified-pane-overlay")
                            .track_focus(if side == SftpPaneSide::Left { &left_focus } else { &right_focus })
                            .debug_selector(|| "sftp-magnified-pane-overlay".into())
                            .absolute()
                            .map(|pane| zoom::position(pane, side, amount, stacked, left_ratio, split_bounds.get().size))
                            .bg(tokens.background)
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .child(render_sftp_pane(
                                tokens,
                                state,
                                side,
                                loading_editor == Some(side),
                                narrow(if side == SftpPaneSide::Left { left_ratio + right_ratio * amount } else { right_ratio + left_ratio * amount }),
                                available_hosts,
                                connected_hosts,
                                editor_label,
                                on_action.clone(),
                                cx,
                            )),
                    )
                })
                .when_some(state.magnified_side, |this, side| {
                    this.child(MagnificationHint { side, tokens: *tokens })
                }),
        )
        // 2. Resizable & collapsible bottom transfer queue (root-captured via ResizeLayoutGlobal)
        .when(state.transfers.iter().any(|t| t.details.parent_id.is_none() && t.in_main_queue()), |this| {
            this.child(render_transfer_queue(
                tokens,
                &ui_tokens,
                state,
                window.viewport_size().height.as_f32(),
                resize_snap,
                None,
                on_action.clone(),
                cx,
            ))
        })
        // 3. Active modal overlay
        .when_some(state.visible_modal(), |this, modal| {
            this.child(render_sftp_modal(tokens, state, modal, on_action, cx))
        })
}

/// Interactive vertical splitter between Left and Right SFTP panes (razor-thin 1px hairline with transparent drag hit area + double-click reset).
pub(super) fn render_split_divider<V: 'static>(
    tokens: &NetcattyTokens,
    split_ratio: f32,
    is_dragging: bool,
    split_bounds: Rc<Cell<Bounds<Pixels>>>,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let hover_bg = tokens.primary.alpha(0.14);
    let line_color = if is_dragging {
        tokens.primary.alpha(0.75)
    } else {
        tokens.border.alpha(0.70)
    };
    let on_reset = on_action;

    div()
        .id("sftp-split-divider")
        .absolute()
        .top_0()
        .bottom_0()
        .left(relative(split_ratio))
        .ml(px(-3.5))
        .w(px(7.0))
        .when(is_dragging, |s| s.bg(tokens.primary.alpha(0.18)))
        .flex()
        .flex_row()
        .items_stretch()
        .justify_center()
        .cursor_col_resize()
        .hover(move |s| s.bg(hover_bg))
        .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
            let bw = split_bounds.get().size.width.as_f32().max(400.0);
            ResizeLayoutGlobal::begin_drag(
                window.window_handle().window_id(),
                ResizeTarget::SftpSplit,
                ev.position,
                split_ratio,
                bw,
                cx,
            );
        })
        .on_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
            if event.click_count() >= 2 {
                ResizeLayoutGlobal::set_sftp_split(0.50, cx);
                on_reset(view, SftpAction::ResetSplitRatio, window, cx);
            }
        }))
        .child(div().w(px(1.0)).h_full().bg(line_color))
}

