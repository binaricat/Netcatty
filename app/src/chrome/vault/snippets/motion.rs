//! Only a drag reorder captures visible card positions. A scroll or resize
//! alone never starts an animation, even when the virtual list reuses a row.
use super::*;
use super::super::grid_motion::{GridMotion, remaining};
use std::{
    cell::RefCell,
    collections::HashMap,
    rc::{Rc, Weak},
    time::Instant,
};

#[derive(Default, Clone, Debug)]
pub(crate) struct Motion(Rc<RefCell<State>>, GridMotion<LibraryEntry>);

#[derive(Default, Debug)]
struct State {
    now: Option<Instant>,
    sources: HashMap<LibraryEntry, Fade>,
    line: Option<((LibraryEntry, Placement), Instant)>,
    source: Option<(LibraryEntry, Weak<()>)>,
    zone: Option<(LibraryEntry, Placement)>,
}

impl Motion {
    pub(super) fn begin(&self, entry: LibraryEntry) -> Rc<()> {
        let token = Rc::new(());
        self.0.borrow_mut().zone = None;
        self.0.borrow_mut().source = Some((entry, Rc::downgrade(&token)));
        token
    }
    pub(super) fn dragging(&self, entry: &LibraryEntry) -> bool {
        self.0
            .borrow()
            .source
            .as_ref()
            .is_some_and(|(id, t)| id == entry && t.strong_count() > 0)
    }
    pub(super) fn target(
        &self,
        entry: &LibraryEntry,
        placement: Option<Placement>,
        window: &mut Window,
    ) {
        let mut state = self.0.borrow_mut();
        if placement.is_none() && !state.zone.as_ref().is_some_and(|(e, _)| e == entry) {
            return;
        }
        let next = placement.map(|p| (entry.clone(), p));
        if state.zone != next {
            state.zone = next;
            window.refresh();
        }
    }

    pub(super) fn indicator(
        &self,
        entry: &LibraryEntry,
        grid: bool,
        ui: UiTokens,
    ) -> Option<AnyElement> {
        let state = self.0.borrow();
        let (target, placement) = state.zone.as_ref()?;
        if target != entry || state.source.as_ref()?.1.strong_count() == 0 {
            return None;
        }
        if *placement == Placement::Inside {
            return Some(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(px(if grid {
                        RADIUS_XL
                    } else {
                        VAULT_LIST_ROW_RADIUS
                    }))
                    .border_1()
                    .border_color(ui.primary.alpha(0.55))
                    .bg(ui.primary.alpha(0.08))
                    .debug_selector(|| "snippet-drop-inside".into())
                    .into_any_element(),
            );
        }
        // Grid entries move immediately. A list shows the insertion edge until drop.
        if grid {
            return None;
        }
        let before = *placement == Placement::Before;
        let (opacity, inset) = if let (Some((_, start)), Some(now)) = (&state.line, state.now) {
            let fade = Fade {
                changed: *start,
                start: 0.,
                active: true,
            };
            (
                fade.value(now, 90.),
                0.02 * remaining(now.saturating_duration_since(*start).as_secs_f32() / 0.14),
            )
        } else {
            (1., 0.)
        };
        Some(
            div()
                .absolute()
                .left(px(8.))
                .right(px(8.))
                .opacity(opacity)
                .h(px(2.))
                .rounded_full()
                .debug_selector(|| "snippet-drop-line".into())
                .when(before, |d| d.top(px(-1.)))
                .when(!before, |d| d.bottom(px(-1.)))
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(relative(inset))
                        .right(relative(inset))
                        .rounded_full()
                        .debug_selector(|| "snippet-drop-ink".into())
                        .bg(ui.primary)
                        .shadow(vec![
                            BoxShadow::new(px(0.), px(0.), ui.background).spread_radius(px(1.)),
                            BoxShadow::new(px(0.), px(0.), ui.primary.alpha(0.36))
                                .blur_radius(px(12.)),
                        ]),
                )
                .into_any_element(),
        )
    }
    pub(super) fn prepare(&self, cx: &App) {
        self.1.prepare(cx);
    }
    pub(super) fn frame(&self, grid: bool, cx: &App) -> bool {
        self.1.frame(grid, cx);
        Self::fades(
            &mut self.0.borrow_mut(),
            cx.background_executor().now(),
            cx.reduce_motion(),
        )
    }
    pub(super) fn slide(&self, entry: LibraryEntry, el: impl IntoElement) -> AnyElement {
        self.1.slide(entry, el)
    }
}

#[cfg(all(test, feature = "ui-tests"))]
impl SnippetsState {
    pub(crate) fn painted_card(&self, id: &str) -> (Point<Pixels>, bool) {
        let entry = LibraryEntry::Item(id.into());
        (
            self.motion.1.painted(&entry),
            self.motion.dragging(&entry),
        )
    }
}
#[derive(Debug)]
struct Fade {
    changed: Instant,
    start: f32,
    active: bool,
}
impl Fade {
    fn value(&self, now: Instant, ms: f32) -> f32 {
        let t =
            (now.saturating_duration_since(self.changed).as_secs_f32() * 1000. / ms).clamp(0., 1.);
        let mut lo = 0.;
        let mut hi = 1.;
        // CSS ease (0.25, 0.1, 0.25, 1)
        for _ in 0..14 {
            let u = (lo + hi) * 0.5;
            if 0.75 * u * (1. - u) + u * u * u < t {
                lo = u
            } else {
                hi = u
            }
        }
        let k = if t >= 1. {
            1.
        } else {
            0.3 * lo * (1. - lo) * (1. - lo) + lo * lo * (3. - 2. * lo)
        };
        self.start + (if self.active { 1. } else { 0. } - self.start) * k
    }
}
impl Motion {
    fn fades(state: &mut State, now: Instant, reduced: bool) -> bool {
        let current = state
            .source
            .as_ref()
            .filter(|(_, t)| t.strong_count() > 0)
            .map(|(e, _)| e.clone());
        if reduced {
            state.sources.clear();
            state.line = None;
            return false;
        }
        if let Some(e) = &current {
            state.sources.entry(e.clone()).or_insert(Fade {
                changed: now,
                start: 0.,
                active: true,
            });
        }
        let mut animating = false;
        state.sources.retain(|e, fade| {
            let active = current.as_ref() == Some(e);
            if fade.active != active {
                *fade = Fade {
                    changed: now,
                    start: fade.value(now, 150.),
                    active,
                };
            }
            let pending = now.saturating_duration_since(fade.changed).as_millis() < 150;
            animating |= pending;
            pending || active
        });
        let zone = state
            .zone
            .clone()
            .filter(|(_, p)| current.is_some() && *p != Placement::Inside);
        if state.line.as_ref().map(|(z, _)| z) != zone.as_ref() {
            state.line = zone.map(|z| (z, now));
        }
        state.now = Some(now);
        animating
            || state
                .line
                .as_ref()
                .is_some_and(|(_, start)| now.saturating_duration_since(*start).as_millis() < 140)
    }
    pub(super) fn opacity(&self, entry: &LibraryEntry) -> f32 {
        let state = self.0.borrow();
        if let (Some(f), Some(now)) = (state.sources.get(entry), state.now) {
            return 1. - 0.55 * f.value(now, 150.);
        }
        if self.dragging(entry) {
            0.45
        } else {
            1.
        }
    }
}

#[::core::prelude::v1::test]
fn source_reversal_and_marker_timing_follow_drag_lifetime() {
    let motion = Motion::default();
    let now = Instant::now();
    let ms = std::time::Duration::from_millis;
    let e = LibraryEntry::Item("a".into());
    let b = LibraryEntry::Item("b".into());
    let token = motion.begin(e.clone());
    let tick = |n, reduced| Motion::fades(&mut motion.0.borrow_mut(), now + ms(n), reduced);
    assert!(tick(0, false));
    assert_eq!(motion.opacity(&e), 1.);
    tick(60, false);
    let mid = motion.opacity(&e);
    assert!(mid < 1. && mid > 0.45);
    drop(token);
    let next = motion.begin(b.clone());
    assert!(tick(60, false));
    assert_eq!(motion.opacity(&e), mid);
    assert_eq!(motion.opacity(&b), 1.);
    assert!(!tick(210, false));
    assert_eq!(motion.opacity(&e), 1.);
    assert!((motion.opacity(&b) - 0.45).abs() < 1e-5);
    motion.0.borrow_mut().zone = Some((e, Placement::Before));
    assert!(tick(220, false));
    assert!(tick(359, false));
    assert!(!tick(360, false));
    assert!(!tick(361, true));
    assert_eq!(motion.opacity(&b), 0.45);
    drop(next);
    assert!(!tick(362, true));
    assert_eq!(motion.opacity(&b), 1.);
}
