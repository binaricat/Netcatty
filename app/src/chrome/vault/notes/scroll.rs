use super::*;

/// Read the editor's own position, including outline jumps and keyboard scrolling.
/// Wheel events alone also fire on documents that have nowhere to scroll.
#[derive(Clone)]
pub(super) enum DocumentScroll {
    Markdown(ScrollHandle),
    Source(Entity<EditorState>),
}

impl DocumentScroll {
    pub(super) fn for_body(
        owner: WindowId,
        key: &str,
        mode: NoteEditorMode,
        cx: &App,
    ) -> Option<Self> {
        if mode == NoteEditorMode::Source {
            get_code_editor_entity(owner, key, cx).map(Self::Source)
        } else {
            get_block_editor_entity(owner, key, cx)?
                .read(cx)
                .scroll_handle()
                .map(Self::Markdown)
        }
    }

    pub(super) fn distance(&self, cx: &App) -> Pixels {
        let y = match self {
            // Wheel deltas can temporarily overshoot the current document.
            // Do not turn overscroll into new scrollable space on a short note.
            Self::Markdown(handle) => handle.offset().y.max(-handle.max_offset().y),
            Self::Source(editor) => px(editor.read(cx).scroll_y_f64() as f32),
        };
        (-y).max(px(0.))
    }

    fn to_top(&self, w: &mut Window, cx: &mut App) {
        match self {
            Self::Markdown(handle) => handle.set_offset(point(handle.offset().x, px(0.))),
            Self::Source(editor) => editor.update(cx, |ed, cx| ed.set_scroll_y_f64(0., cx)),
        }
        w.refresh();
    }

    pub(super) fn button(&self, ui: UiTokens, label: &'static str) -> impl IntoElement {
        let scroll = self.clone();
        floating_button(
            "note-back-to-top",
            label,
            IconName::ArrowUp,
            ui,
            move |w, cx| {
                scroll.to_top(w, cx);
            },
        )
    }
}

pub(super) fn floating_button(
    id: &'static str,
    label: &'static str,
    icon: IconName,
    ui: UiTokens,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .role(Role::Button)
        .aria_label(label)
        .tab_index(0)
        .tooltip(netcatty_ui::controls::nc_tooltip_builder(label, ui))
        .size(px(36.))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(ui.popover)
        .border_1()
        .border_color(ui.border.alpha(0.65))
        .shadow(ui.shadow_md())
        .text_color(ui.muted_foreground)
        .hover(move |el| {
            el.text_color(ui.primary)
                .border_color(ui.primary.alpha(0.5))
        })
        .block_mouse_except_scroll()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, |_, w, cx| {
            w.prevent_default();
            cx.stop_propagation();
        })
        .on_click(move |_, w, cx| {
            cx.stop_propagation();
            on_click(w, cx);
        })
        .child(Icon::new(icon).size(px(17.)))
}

/// A single timeline per active note. Scroll position only switches the target.
/// Reversals start at the current frame, even if the user immediately scrolls back.
#[derive(Default)]
pub(super) struct HeaderMotion {
    key: String,
    hiding: bool,
    progress: f32,
    last_frame: Option<Instant>,
}

#[derive(Clone, Copy)]
pub(super) struct HeaderEffect {
    pub(super) opacity: f32,
    pub(super) overlap: Pixels,
    pub(super) animating: bool,
}

impl HeaderEffect {
    pub(super) const VISIBLE: Self = Self {
        opacity: 1.,
        overlap: px(0.),
        animating: false,
    };
}

impl HeaderMotion {
    pub(super) fn frame(
        &mut self,
        key: &str,
        distance: Pixels,
        height: Pixels,
        mode: NoteEditorMode,
        now: Instant,
        reduced: bool,
    ) -> HeaderEffect {
        if self.key != key {
            *self = Self {
                key: key.to_owned(),
                ..Self::default()
            };
        }
        if height <= px(0.) {
            return HeaderEffect::VISIBLE;
        }
        // Wait until the text can fill the entire area behind the header.
        // Source scrolls its own gutter and clamps the offset as the view grows.
        let (hide_at, show_at) = if mode == NoteEditorMode::Source {
            (height + px(48.), px(32.))
        } else {
            (height.max(px(96.)), (height - px(24.)).max(px(0.)))
        };
        if let Some(last) = self.last_frame {
            let step = now.saturating_duration_since(last).as_secs_f32() / 0.210;
            let delta = if self.hiding { step } else { -step };
            self.progress = (self.progress + delta).clamp(0., 1.);
        }
        if distance >= hide_at {
            self.hiding = true;
        } else if distance <= show_at {
            self.hiding = false;
        }

        let target = if self.hiding { 1. } else { 0. };
        if reduced {
            self.progress = target;
        }
        self.last_frame = (self.progress != target).then_some(now);

        // Keep all header controls fixed during the fade. Reveal the covered
        // text only once the header is clear, so it never paints over a title.
        let ease = |t: f32| {
            let t = t.clamp(0., 1.);
            t * t * (3. - 2. * t)
        };
        let split = 2. / 3.;
        HeaderEffect {
            opacity: 1. - ease(self.progress / split),
            overlap: height * ease((self.progress - split) / (1. - split)),
            animating: self.last_frame.is_some(),
        }
    }
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn note_header_fades_on_time_after_crossing_the_threshold() {
    let mut motion = HeaderMotion::default();
    let start = Instant::now();
    let mut at = |ms, dy, key| {
        motion.frame(
            key,
            px(dy),
            px(90.),
            NoteEditorMode::Reading,
            start + std::time::Duration::from_millis(ms),
            false,
        )
    };
    assert_eq!(at(0, 42., "one").opacity, 1.);
    assert!(!at(500, 95., "one").animating);
    assert_eq!(at(501, 96., "one").opacity, 1.);
    let fading = at(571, 96., "one");
    assert!((fading.opacity - 0.5).abs() < 0.01);
    assert_eq!(fading.overlap, px(0.));
    let hidden = at(720, 96., "one");
    assert_eq!(hidden.opacity, 0.);
    assert_eq!(hidden.overlap, px(90.));
    assert!(!hidden.animating);
    assert!(!at(900, 80., "one").animating);
    assert!(at(910, 60., "one").animating);
    assert_eq!(at(1200, 60., "one").opacity, 1.);
    assert!(at(1210, 300., "one").animating);
    let halfway = at(1280, 300., "one");
    assert_eq!(at(1280, 0., "one").opacity, halfway.opacity);
    assert_eq!(at(1380, 0., "one").opacity, 1.);
    assert!(at(1400, 300., "one").animating);
    assert_eq!(at(1550, 0., "two").opacity, 1.);
}
