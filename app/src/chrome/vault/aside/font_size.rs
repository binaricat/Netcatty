//! HostDetailsAdvancedSections and GroupSshSettingsSection share the same
//! stepper. Opening it must not materialize an inherited value as an override.
use super::*;
use netcatty_domain::appearance::{MAX_FONT_SIZE, MIN_FONT_SIZE};
use netcatty_terminal::themes::GlobalTerminalAppearance;

#[derive(IntoElement)]
pub(super) struct FontSize {
    pub group: bool,
    pub ui: UiTokens,
}

fn current(group: bool, draft: &HostAsideInteractiveState, global: u8) -> u8 {
    if group {
        draft
            .group_font_size
            .or_else(|| {
                draft
                    .group_protocols
                    .inherited
                    .font_size
                    .filter(|_| !draft.group_global_size)
                    .map(|v| v as u8)
            })
            .unwrap_or(global)
    } else {
        draft.font_size
    }
}

fn change(group: bool, owner: WindowId, next: Option<u8>, cx: &mut App) {
    let global = GlobalTerminalAppearance::current(cx).terminal_font_size as u8;
    if next
        == Some(current(
            group,
            &HostAsideInteractiveState::snapshot(owner, cx),
            global,
        ))
    {
        return;
    }
    HostAsideInteractiveState::update(owner, cx, |draft| {
        if group {
            draft.group_font_size = next;
            draft.group_global_size = next.is_none();
        } else {
            draft.font_size = next.unwrap_or(global);
            draft.font_size_overridden = next.is_some();
            draft.font_size_edited = true;
        }
    });
}

impl RenderOnce for FontSize {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self { group, ui } = self;
        let owner = window.window_handle().window_id();
        let draft = HostAsideInteractiveState::snapshot(owner, cx);
        let global = GlobalTerminalAppearance::current(cx).terminal_font_size as u8;
        let size = current(group, &draft, global);
        let (key, dec, inc, reset, overridden) = if group {
            (
                "group-aside.font-size",
                "group-font-dec",
                "group-font-inc",
                "group-font-size-reset",
                draft.group_font_size.is_some(),
            )
        } else {
            (
                "host-aside.font-size",
                "host-aside-font-dec",
                "host-aside-font-inc",
                "host-font-size-reset",
                draft.font_size_overridden,
            )
        };
        let range = MIN_FONT_SIZE as u32..=MAX_FONT_SIZE as u32;
        let value = size.to_string();
        // The integer validator remembers the last valid edit. Reseed it on
        // button changes or parent/global resets as well as on form changes.
        if UiInputRegistry::value(owner, key, cx) != value {
            UiInputRegistry::forget_prefix(owner, key, cx);
        }
        let first = !UiInputRegistry::contains(owner, key, cx);
        let field = UiInputRegistry::ensure_bounded_integer(key, &value, range.clone(), window, cx);
        if first {
            UiInputRegistry::on_input_change(key, window, cx, move |input, cx| {
                let edited = input.read(cx).value().parse::<u8>();
                if let Ok(n) = edited {
                    if HostAsideInteractiveState::clamp_font_size(i32::from(n)) == n {
                        change(group, owner, Some(n), cx);
                    }
                }
            });
        }
        let step = |id: &'static str, icon: IconName, delta: i32| {
            let next = HostAsideInteractiveState::clamp_font_size(i32::from(size) + delta);
            NcButton::new(id, &ui)
                .variant(NcButtonVariant::Outline)
                .size(NcButtonSize::IconSm)
                .icon(icon)
                .disabled(next == size)
                .on_click(move |_, _, cx| change(group, owner, Some(next), cx))
        };
        let m = netcatty_ui::i18n::Messages::current(cx);
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(step(dec, IconName::Minus, -1))
            .child(crate::ui_bridge::bounded_integer_control(
                key,
                &field,
                range,
                m.text("vault.groups.details.fontSize"),
                64.,
                NcInputSize::Compact,
                &ui,
            ))
            .child(
                div()
                    .text_size(px(14.))
                    .text_color(ui.muted_foreground)
                    .child("pt"),
            )
            .child(step(inc, IconName::Plus, 1))
            .when(overridden, |row| {
                row.child(
                    override_reset(reset, m.text("common.useGlobal"), NcButtonSize::IconXs, &ui)
                        .on_click(move |_, _, cx| change(group, owner, None, cx)),
                )
            })
    }
}
