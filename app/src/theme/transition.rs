//! Each window presents its own incoming app-palette transition. Host switches,
//! initial paints and local preference writes install the final colors at once.
use super::{mix_srgb, NetcattyTokens};
use gpui_kit::{App, Window};
use std::time::{Duration, Instant};

const DURATION: Duration = Duration::from_millis(220);
const CLEANUP: Duration = Duration::from_millis(260);

#[derive(Default)]
pub(crate) struct WindowTheme {
    current: Option<NetcattyTokens>,
    #[cfg(all(test, feature = "ui-tests"))]
    pub(crate) last_painted: Option<NetcattyTokens>,
    previous: Option<(NetcattyTokens, Instant)>,
    main_revision: u64,
    surface: String,
}
impl WindowTheme {
    fn frame(
        &mut self,
        target: NetcattyTokens,
        main_revision: u64,
        surface: &str,
        main: bool,
        allow_animation: bool,
        now: Instant,
        reduced: bool,
    ) -> NetcattyTokens {
        let surface_changed = self.surface != surface;
        let changed_in_main = self.main_revision != main_revision;
        let mut origin = self.current.unwrap_or(target);
        if let Some((from, started)) = self.previous {
            origin = interpolate(from, origin, now.saturating_duration_since(started));
        }
        let old = self.current.replace(target);
        if reduced || !allow_animation || surface_changed || old.is_none() {
            self.previous = None;
        } else if old.is_some_and(|old| old != target) {
            self.previous = (changed_in_main != main).then_some((origin, now));
        }
        self.main_revision = main_revision;
        if surface_changed {
            self.surface.clear();
            self.surface.push_str(surface);
        }
        if let Some((from, start)) = self.previous {
            let elapsed = now.saturating_duration_since(start);
            if elapsed < CLEANUP {
                return interpolate(from, target, elapsed);
            }
            self.previous = None;
        }
        target
    }

    pub(crate) fn paint(
        &mut self,
        target: NetcattyTokens,
        main_revision: u64,
        surface: &str,
        main: bool,
        allow_animation: bool,
        window: &mut Window,
        cx: &App,
    ) -> NetcattyTokens {
        let value = self.frame(
            target,
            main_revision,
            surface,
            main,
            allow_animation,
            cx.background_executor().now(),
            cx.reduce_motion(),
        );
        #[cfg(all(test, feature = "ui-tests"))]
        {
            self.last_painted = Some(value);
        }
        if self.previous.is_some() {
            window.on_next_frame(|w, _| w.refresh());
        }
        value
    }
}

fn interpolate(start: NetcattyTokens, end: NetcattyTokens, elapsed: Duration) -> NetcattyTokens {
    if elapsed.is_zero() {
        return NetcattyTokens { resolved_mode: end.resolved_mode, palette_id: end.palette_id, ..start };
    }
    if elapsed >= DURATION {
        return end;
    }
    let progress = gpui_kit::base::animation::cubic_bezier(0.4, 0., 0.2, 1.)(
        elapsed.as_secs_f32() / DURATION.as_secs_f32(),
    );
    let mut value = end;
    macro_rules! colors { ($($key:ident),*)=>{$(value.$key=mix_srgb(end.$key,start.$key,progress);)*}; }
    colors!(
        background,
        foreground,
        card,
        card_foreground,
        popover,
        popover_foreground,
        primary,
        primary_foreground,
        secondary,
        secondary_foreground,
        muted,
        muted_foreground,
        accent,
        accent_foreground,
        destructive,
        destructive_foreground,
        border,
        input,
        ring,
        top_tabs_bg,
        top_tabs_fg,
        top_tabs_muted,
        top_tabs_active_bg,
        top_tabs_hover_bg,
        host_tree_bg,
        host_tree_fg,
        host_tree_muted,
        host_tree_separator,
        host_tree_row_hover,
        host_tree_row_active,
        host_tree_row_drop,
        host_tree_folder_fg,
        terminal_bg,
        terminal_fg,
        terminal_muted,
        terminal_border,
        terminal_prompt_user,
        terminal_prompt_path,
        status_connected
    );
    value
}
