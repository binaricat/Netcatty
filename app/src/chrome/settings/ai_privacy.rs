//! Settings > AI > Tool Access > AI privacy (`components/settings/tabs/ai/AIPrivacySection.tsx`
//! and the shared `ToolSettingsDialog.tsx`).
//!
//! The section shows the persisted summary and opens a bounded dialog. The dialog keeps an
//! atomic draft. Cancel and X discard it; Escape and backdrop ask before dropping a failed,
//! modified draft. Apply commits the trimmed draft in one write. While the commit is in
//! flight the dialog is busy: controls, close, Escape and backdrop are blocked and the button
//! reads `Applying...`. A second window writing the same setting while a dirty draft is open
//! raises a conflict instead of overwriting it.

use crate::chrome::settings::sidebar_search::SearchTarget as _;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
#[cfg(not(test))]
use std::time::Duration;
use std::time::{Instant, SystemTime};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_domain::ai_privacy::AiPrivacyConfig;
use netcatty_forms::NcMultilineTextarea;
use netcatty_ui::i18n::Messages;
use netcatty_ui::prelude::*;
use serde_json::json;

use crate::chrome::settings::sections::{section_header, setting_card, setting_row, view_value_cb};
use crate::chrome::settings::{AiSubTab, SettingsState, SettingsTab, SettingsWindowView};
use crate::runtime::settings_runtime::{SETTINGS_FILE_NAME, SettingsRuntime};
use crate::theme::NetcattyTokens;
use crate::ui_bridge::{UiInputRegistry, to_ui_tokens};

const CIDR_INPUT: &str = "settings.ai.privacy.cidrs";
const PATTERN_INPUT: &str = "settings.ai.privacy.patterns";
struct PrivacyInputBindings;
impl Global for PrivacyInputBindings {}
const CIDR_PLACEHOLDER: &str = "192.0.2.0/24\n2001:db8::/32";
const PATTERN_PLACEHOLDER: &str = "INTERNAL_[A-Z0-9]+";
/// `rows={3}` on a `text-xs` textarea: three 16px lines, `py-1.5` and the 1px border.
const TEXTAREA_HEIGHT: f32 = 62.0;
/// Electron `text-xs` / `px-2 py-1.5` on the privacy textareas.
const TEXTAREA_FONT_SIZE: f32 = 12.0;
const TEXTAREA_PADDING_X: f32 = 8.0;
const TEXTAREA_PADDING_Y: f32 = 6.0;
/// Measured Electron `DialogContent` corner radius.
const DIALOG_RADIUS: f32 = 10.4;

type FileStamp = (SystemTime, u64);

#[cfg(not(test))]
const DISK_SYNC_COOLDOWN: Duration = Duration::from_millis(500);

struct DiskSyncGate {
    was_visible: bool,
    last_checked: Option<Instant>,
}

static SYNC_GATES: std::sync::LazyLock<
    parking_lot::Mutex<HashMap<gpui_kit::WindowId, DiskSyncGate>>,
> = std::sync::LazyLock::new(|| parking_lot::Mutex::new(HashMap::new()));

pub(super) fn invalidate_sync_cooldown(window_id: gpui_kit::WindowId) {
    if let Some(gate) = SYNC_GATES.lock().get_mut(&window_id) {
        gate.last_checked = None;
    }
}

pub(super) fn forget_sync_cooldown(window_id: gpui_kit::WindowId) {
    SYNC_GATES.lock().remove(&window_id);
}

fn file_stamp(path: &Path) -> Option<FileStamp> {
    let metadata = std::fs::metadata(path).ok()?;
    Some((metadata.modified().ok()?, metadata.len()))
}

fn settings_path(view: &SettingsWindowView) -> Option<PathBuf> {
    view.settings_runtime
        .as_ref()
        .map(|runtime| runtime.root_dir().join(SETTINGS_FILE_NAME))
}

/// Split a textarea value the way `String.split(/\r?\n/)` does.
fn lines(raw: &str) -> impl Iterator<Item = &str> {
    raw.split('\n').map(|line| line.strip_suffix('\r').unwrap_or(line))
}

/// Seed the draft from the persisted settings (`changeOpen` in the reference).
fn reset_draft(view: &mut SettingsWindowView) {
    let saved = view.state.ai_privacy.clone();
    view.state.ai_privacy_base = saved.clone();
    view.state.ai_privacy_draft_enabled = saved.enabled;
    view.state.ai_privacy_draft_private_ips = saved.redact_private_ips;
    view.state.ai_privacy_draft_cidrs = saved.cidrs.join("\n");
    view.state.ai_privacy_draft_patterns = saved.patterns.join("\n");
    view.state.ai_privacy_draft_error = None;
    view.ai_privacy_confirm_discard = false;
    view.state.ai_privacy_conflict = false;
}

fn forget_textareas(window: &Window, cx: &mut App) {
    let owner = window.window_handle().window_id();
    UiInputRegistry::remove_textarea(owner, CIDR_INPUT, cx);
    UiInputRegistry::remove_textarea(owner, PATTERN_INPUT, cx);
}

fn draft_dirty(view: &SettingsWindowView, window: &Window, cx: &App) -> bool {
    let base = &view.state.ai_privacy_base;
    let owner = window.window_handle().window_id();
    view.state.ai_privacy_draft_enabled != base.enabled
        || view.state.ai_privacy_draft_private_ips != base.redact_private_ips
        || UiInputRegistry::value(owner, CIDR_INPUT, cx) != base.cidrs.join("\n")
        || UiInputRegistry::value(owner, PATTERN_INPUT, cx) != base.patterns.join("\n")
}

pub(super) fn hydrate(state: &mut SettingsState, runtime: &SettingsRuntime) {
    state.ai_privacy_base = state.ai_privacy.clone();
    state.ai_privacy_snapshot = runtime.privacy_snapshot();
    state.ai_privacy_stamp = file_stamp(&runtime.root_dir().join(SETTINGS_FILE_NAME));
}

/// Re-read the persisted value when another window wrote `settings.json`.
pub(super) fn sync_from_disk(
    view: &mut SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    let visible = view.state.ai_privacy_open
        || (view.active_tab == SettingsTab::Ai && view.state.ai_sub_tab == AiSubTab::Tools);
    let window_id = window.window_handle().window_id();
    {
        let mut gates = SYNC_GATES.lock();
        let gate = gates.entry(window_id).or_insert(DiskSyncGate {
            was_visible: false,
            last_checked: None,
        });
        if !visible {
            gate.was_visible = false;
            return;
        }
        let just_entered = !gate.was_visible;
        gate.was_visible = true;
        #[cfg(not(test))]
        if !just_entered
            && gate
                .last_checked
                .is_some_and(|last| last.elapsed() < DISK_SYNC_COOLDOWN)
        {
            return;
        }
        #[cfg(test)]
        let _ = just_entered;
        gate.last_checked = Some(Instant::now());
    }
    sync_from_disk_now(view, window, cx);
}

fn sync_from_disk_now(
    view: &mut SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    let Some(path) = settings_path(view) else {
        return;
    };
    let current = file_stamp(&path);
    if current == view.state.ai_privacy_stamp {
        return;
    }
    reload_privacy(view, window, cx);
}

fn reload_privacy(view: &mut SettingsWindowView, window: &mut Window, cx: &mut Context<SettingsWindowView>) {
    let current = settings_path(view).and_then(|path| file_stamp(&path));
    let Some(root) = view.settings_runtime.as_ref().map(|runtime| runtime.root_dir().to_path_buf()) else {
        return;
    };
    let Ok(fresh) = SettingsRuntime::open_in_dir(root) else {
        return;
    };
    view.state.ai_privacy_stamp = current;
    let snapshot = fresh.privacy_snapshot();
    if snapshot == view.state.ai_privacy_snapshot {
        return;
    }
    view.state.ai_privacy_snapshot = snapshot;
    let saved = fresh.saved_ai_privacy();
    view.state.ai_privacy_error = saved.as_ref().err().map(|error| error.to_string());
    view.state.ai_privacy = saved.unwrap_or_default().unwrap_or_default();
    if view.state.ai_privacy_open && (view.state.ai_privacy_conflict || view.state.ai_privacy_applying || draft_dirty(view, window, cx)) {
        // Keep the user's edits and block Apply until they reload the saved settings. The
        // persisted value still follows the other window, so Cancel and reopen load it.
        view.state.ai_privacy_conflict = true;
        return;
    }
    reset_draft(view);
    if view.state.ai_privacy_open {
        UiInputRegistry::set_value(CIDR_INPUT, &view.state.ai_privacy_draft_cidrs, window, cx);
        UiInputRegistry::set_value(PATTERN_INPUT, &view.state.ai_privacy_draft_patterns, window, cx);
    }
}

pub(super) fn open(
    view: &mut SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    if view.state.ai_privacy_applying {
        return;
    }
    sync_from_disk_now(view, window, cx);
    forget_textareas(window, cx);
    reset_draft(view);
    view.state.ai_privacy_open = true;
    view.state.ai_privacy_applied = false;
}

fn request_dismiss(view: &mut SettingsWindowView, window: &mut Window, cx: &mut Context<SettingsWindowView>) {
    if view.state.ai_privacy_applying || !view.state.ai_privacy_open {
        return;
    }
    if (view.state.ai_privacy_draft_error.is_some() || view.state.ai_privacy_conflict)
        && draft_dirty(view, window, cx) {
        view.ai_privacy_confirm_discard = true;
    } else {
        discard(view, window, cx);
    }
    cx.notify();
}

fn keep_editing(view: &mut SettingsWindowView, window: &mut Window, cx: &mut Context<SettingsWindowView>) {
    view.ai_privacy_confirm_discard = false;
    view.ai_privacy_error_focus.focus(window, cx);
    cx.notify();
}

/// Explicit cancellation drops the draft without saving it.
pub(super) fn discard(
    view: &mut SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    if view.state.ai_privacy_applying {
        return;
    }
    forget_textareas(window, cx);
    view.state.ai_privacy_open = false;
    reset_draft(view);
    view.ai_privacy_opener_focus.focus(window, cx);
}

/// Start the commit. The draft is snapshotted here; validation precedes persistence and the
/// write happens once, so duplicate clicks, edits, Escape and the close button are blocked
/// until `finish_apply` reports back.
pub(super) fn apply(
    view: &mut SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    if !view.state.ai_privacy_open || view.ai_privacy_confirm_discard || view.state.ai_privacy_applying || view.state.ai_privacy_conflict {
        return;
    }
    let owner = window.window_handle().window_id();
    let cidrs_raw = UiInputRegistry::value(owner, CIDR_INPUT, cx);
    let patterns_raw = UiInputRegistry::value(owner, PATTERN_INPUT, cx);
    let cidrs: Vec<String> = lines(&cidrs_raw)
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect();
    // Patterns keep leading and trailing whitespace; only blank lines are dropped.
    let patterns: Vec<String> = lines(&patterns_raw)
        .filter(|line| !line.trim().is_empty())
        .map(str::to_owned)
        .collect();
    let draft = json!({
        "enabled": view.state.ai_privacy_draft_enabled,
        "redactPrivateIps": view.state.ai_privacy_draft_private_ips,
        "cidrs": cidrs,
        "patterns": patterns,
    });
    view.state.ai_privacy_applying = true;
    view.state.ai_privacy_applied = false;
    let validation = cx.background_executor().spawn(async move { AiPrivacyConfig::parse(draft) });
    cx.spawn_in(window, async move |this, cx| {
        let parsed = validation.await;
        let _ = this.update_in(cx, |view, window, cx| {
            sync_from_disk_now(view, window, cx);
            finish_apply(view, window, parsed, cx);
            cx.notify();
        });
    })
    .detach();
}

fn finish_apply(
    view: &mut SettingsWindowView,
    window: &mut Window,
    parsed: Result<AiPrivacyConfig, &'static str>,
    cx: &mut Context<SettingsWindowView>,
) {
    if view.state.ai_privacy_conflict {
        view.state.ai_privacy_applying = false;
        return;
    }
    let write = parsed.map_err(str::to_owned).and_then(|config| {
        view.settings_runtime.as_mut()
            .ok_or_else(|| "Settings storage is unavailable.".to_owned())?
            .save_ai_privacy(view.state.ai_privacy_snapshot.as_ref(), &config)
            .map_err(|error| error.to_string())?;
        Ok(config)
    });
    match write {
        Ok(saved) => {
            view.state.ai_privacy_applying = false;
            view.state.ai_privacy_snapshot = Some(json!(&saved));
            netcatty_transport::external_mcp_loopback::shared().sync_privacy(saved.clone());
            view.state.ai_privacy = saved;
            view.state.ai_privacy_error = None;
            view.state.ai_privacy_applied = true;
            view.state.ai_privacy_open = false;
            forget_textareas(window, cx);
            reset_draft(view);
            view.state.ai_privacy_stamp = settings_path(view).and_then(|path| file_stamp(&path));
            // `onApply` returns focus to the button that opened the dialog.
            window.focus(&view.ai_privacy_opener_focus, cx);
        }
        Err(error) => {
            reload_privacy(view, window, cx);
            // GPUI runs next-frame callbacks before drawing and presenting the error.
            // A queued Escape can therefore arrive through the new keyboard handler.
            let settings = cx.weak_entity();
            window.on_next_frame(move |window, cx| {
                let _ = settings.update(cx, |view, cx| {
                    view.state.ai_privacy_draft_error = Some(error);
                    view.state.ai_privacy_applying = false;
                    window.focus(&view.ai_privacy_error_focus, cx);
                    cx.notify();
                });
            });
        }
    }
}

fn paragraph(tokens: &NetcattyTokens, text: &str) -> Div {
    div()
        .text_size(px(12.))
        .line_height(px(20.))
        .text_color(tokens.muted_foreground)
        .child(text.to_owned())
}

// Positions are measured after wrapping and textarea resizing, in window coordinates.
#[derive(Clone, Default)]
struct PrivacyScroll {
    body: ScrollHandle,
    fields: std::rc::Rc<std::cell::Cell<[Bounds<Pixels>; 4]>>,
}

impl PrivacyScroll {
    fn record(&self, index: usize, bounds: Bounds<Pixels>) {
        let mut fields = self.fields.get();
        fields[index] = bounds;
        self.fields.set(fields);
    }

    fn reveal(&self, index: usize) {
        let Some(target) = self.fields.get().get(index).copied() else {
            return;
        };
        let viewport = self.body.bounds();
        if target.top() < viewport.top() || target.bottom() > viewport.bottom() {
            // Chromium scrolls the caret into view. For a fresh textarea this is
            // the first line (1px border, 6px padding and half a 16px line).
            let center = if index >= 2 {
                target.top() + px(1. + TEXTAREA_PADDING_Y + 8.)
            } else {
                target.center().y
            };
            let delta = viewport.center().y - center;
            let y = (self.body.offset().y + delta).clamp(-self.body.max_offset().y, px(0.));
            self.body.set_offset(point(px(0.), y));
        }
    }
}

fn resizable_textarea(
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
    tokens: &NetcattyTokens,
    ui: &UiTokens,
    key: &'static str,
    handle_id: &'static str,
    scroll: &PrivacyScroll,
    index: usize,
    label: &str,
    description: &str,
    state: &Entity<gpui_kit::component::input::TextareaState>,
    disabled: bool,
) -> Div {
    let (height, handle) = netcatty_forms::textarea_resize_grip(
        key.into(),
        handle_id,
        TEXTAREA_HEIGHT,
        ui.muted_foreground,
        window,
        cx,
    );
    let focus = state.read(cx).focus_handle(cx);
    let measured = scroll.clone();
    let target = scroll.clone();
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .pb(px(6.))
        .on_children_prepainted(move |bounds, _, _| {
            if let Some(input) = bounds.last() {
                measured.record(index, *input);
            }
        })
        .child(
            div()
                .id(SharedString::from(format!("{key}-label")))
                .debug_selector(move || format!("{key}-label"))
                .flex()
                .flex_col()
                .gap(px(4.))
                .when(!disabled, |el| {
                    el.on_click(move |_, w, cx| {
                        focus.focus(w, cx);
                        target.reveal(index);
                        w.refresh();
                    })
                })
                .child(
                    div()
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.foreground)
                        .child(label.to_owned()),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .text_color(tokens.muted_foreground)
                        .child(description.to_owned()),
                ),
        )
        .child(
            div()
                .id(key)
                .key_context("PrivacyTextarea")
                .debug_selector(move || key.to_string())
                .relative()
                .w_full()
                .h(px(height))
                .when(!disabled, |el| {
                    el.on_mouse_down(MouseButton::Left, {
                        let input = state.clone();
                        move |_, window, cx| input.read(cx).focus_handle(cx).focus(window, cx)
                    })
                })
                .child(
                    NcMultilineTextarea::new(state, ui)
                        .aria_label(label.to_owned())
                        .monospace(true)
                        .compact()
                        .font_size(TEXTAREA_FONT_SIZE)
                        .padding_x(TEXTAREA_PADDING_X)
                        .padding_y(TEXTAREA_PADDING_Y)
                        .disabled(disabled)
                        .h_full(),
                )
                .when(!disabled, |el| el.child(handle)),
        )
}

pub(super) fn render_section(
    view: &SettingsWindowView,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let messages = Messages::current(cx);
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let saved = &view.state.ai_privacy;
    let summary = format!(
        "{}: {} · {}",
        messages.text("ai.privacy.privateIps"),
        messages.text(if saved.redact_private_ips {
            "common.enabled"
        } else {
            "common.disabled"
        }),
        messages.format(
            "ai.toolSettings.ruleSummary",
            &[
                ("cidrs", &saved.cidrs.len().to_string()),
                ("patterns", &saved.patterns.len().to_string()),
            ],
        ),
    );
    div().w_full().flex().flex_col().gap(px(8.))
        .child(section_header(&tokens, messages.text("ai.privacy.title")).min_h(px(32.)))
        .child(
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(paragraph(&tokens, messages.text("ai.privacy.description")))
            .child(paragraph(&tokens, messages.text("ai.privacy.boundary")))
            .child(setting_card(
                &tokens,
                vec![setting_row(
                    &tokens,
                    messages.text(if saved.enabled {
                        "ai.toolSettings.privacyOn"
                    } else {
                        "ai.toolSettings.privacyOff"
                    }),
                    Some(&summary),
                    view.tool_opener("ai-privacy-configure", messages.text("ai.toolSettings.configurePrivacy"),
                        &view.ai_privacy_opener_focus, cx, |view, window, cx| {
                            open(view, window, cx);
                            cx.notify();
                        }),
                ).at_setting("ai-privacy", view, cx)],
            ))
            .when_some(
                view.state
                    .ai_privacy_error
                    .clone()
                    .filter(|_| !view.state.ai_privacy_open),
                |body, error| {
                    body.child(
                        div()
                            .text_size(px(12.))
                            .text_color(tokens.destructive)
                            .child(format!("{} {}", messages.text("ai.privacy.failed"), error)),
                    )
                },
            )
            .when(
                view.state.ai_privacy_applied && !view.state.ai_privacy_open,
                |body| {
                    body.child(
                        div()
                            .text_size(px(12.))
                            .text_color(ui.emerald())
                            .child(messages.text("ai.privacy.applied")),
                    )
                },
            ),
    )
    .into_any_element()
}

pub(super) fn render_dialog(
    view: &SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> Option<AnyElement> {
    if !view.state.ai_privacy_open {
        return None;
    }
    let messages = Messages::current(cx);
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let applying = view.state.ai_privacy_applying;
    let cidrs = UiInputRegistry::ensure_textarea(
        CIDR_INPUT,
        &view.state.ai_privacy_draft_cidrs,
        CIDR_PLACEHOLDER,
        window,
        cx,
    );
    let patterns = UiInputRegistry::ensure_textarea(
        PATTERN_INPUT,
        &view.state.ai_privacy_draft_patterns,
        PATTERN_PLACEHOLDER,
        window,
        cx,
    );
    let dirty = draft_dirty(view, window, cx);
    let conflict = view.state.ai_privacy_conflict;
    let error = view.state.ai_privacy_draft_error.as_ref().or(view.state.ai_privacy_error.as_ref());
    let apply_disabled = applying || conflict || (!dirty && error.is_none());
    let apply_label = messages.text(if applying { "ai.privacy.applying" } else { "ai.privacy.apply" });
    // Let the dialog handle Tab instead of the multiline input's indentation actions.
    if !cx.has_global::<PrivacyInputBindings>() {
        cx.bind_keys(["tab", "shift-tab", "escape"].map(|key| {
            KeyBinding::new(key, NoAction, Some("PrivacyTextarea > Input"))
        }));
        cx.set_global(PrivacyInputBindings);
    }
    let scroll = window.use_keyed_state("ai-privacy-scroll", cx, |_, _| PrivacyScroll::default())
        .read(cx).clone();
    let tab_scroll = scroll.clone();
    let toggle_scroll = scroll.clone();
    let controls = window.use_keyed_state("ai-privacy-controls", cx, |window, cx| {
        let handles: [FocusHandle; 5] = std::array::from_fn(|_| cx.focus_handle());
        handles[0].focus(window, cx);
        handles
    });
    let [enable, private, cancel, submit, close] = controls.read(cx).clone();
    if view.ai_privacy_confirm_discard {
        let entity = cx.entity();
        let handles = window.use_keyed_state("ai-privacy-confirm-controls", cx, |w, cx| {
            let keep = cx.focus_handle();
            keep.focus(w, cx);
            [keep, cx.focus_handle()]
        });
        let [keep, drop_draft] = handles.read(cx).clone();
        return Some(NcDialog::new("ai-privacy-confirm", messages.text("ai.privacy.discardPrompt"), &ui)
            .width(440.)
            .hide_close_button(true)
            .confirm_keyboard(&close, cx.listener(move |view, event: &KeyDownEvent, w, cx| {
                let [keep, drop_draft] = handles.read(cx).clone();
                match event.keystroke.key.as_str() {
                    "escape" => keep_editing(view, w, cx),
                    "tab" => {
                        let next = if keep.is_focused(w) { drop_draft } else { keep };
                        next.focus(w, cx);
                    }
                    "enter" | "space" if drop_draft.is_focused(w) => {
                        discard(view, w, cx);
                        cx.notify();
                    }
                    "enter" | "space" => keep_editing(view, w, cx),
                    _ => return,
                }
                cx.stop_propagation();
                w.prevent_default();
            }))
            .on_dismiss(move |w, cx| entity.update(cx, |view, cx| keep_editing(view, w, cx)))
            .footer(div().flex().gap(px(8.))
                .child(NcButton::new("ai-privacy-keep", &ui)
                    .accessibility_label(messages.text("ai.privacy.keepEditing"))
                    .track_focus(&keep)
                    .label(messages.text("ai.privacy.keepEditing"))
                    .on_click(cx.listener(|view, _, w, cx| keep_editing(view, w, cx))))
                .child(NcButton::new("ai-privacy-discard", &ui)
                    .accessibility_label(messages.text("sftp.editor.discardChanges"))
                    .track_focus(&drop_draft)
                    .variant(NcButtonVariant::Destructive)
                    .label(messages.text("sftp.editor.discardChanges"))
                    .on_click(cx.listener(|view, _, w, cx| {
                        discard(view, w, cx);
                        cx.notify();
                    }))))
            .into_any_element());
    }
    let mut order = vec![
        enable.clone(), private.clone(), cidrs.read(cx).focus_handle(cx),
        patterns.read(cx).focus_handle(cx), cancel.clone(),
    ];
    if !apply_disabled {
        order.push(submit.clone());
    }
    order.push(close.clone());
    let entity = cx.entity();
    let mut alerts: Vec<AnyElement> = Vec::new();
    if conflict {
        alerts.push(
            div()
                .text_size(px(12.))
                .text_color(tokens.destructive)
                .child(messages.text("ai.toolSettings.conflict"))
                .into_any_element(),
        );
    }
    if let Some(error) = error {
        let message = format!("{} {}", messages.text("ai.privacy.failed"), error);
        alerts.push(
            div()
                .id("ai-privacy-error")
                .role(Role::Alert)
                .aria_label(message.clone())
                .debug_selector(|| "ai-privacy-error".to_string())
                .track_focus(&view.ai_privacy_error_focus)
                .text_size(px(12.))
                .text_color(tokens.destructive)
                .child(message)
                .into_any_element(),
        );
    }
    let switch = |id: &'static str, checked: bool, apply: fn(&mut SettingsWindowView)| {
        NcSwitch::new(id, checked, &ui)
            .size(NcSwitchSize::Compact)
            .disabled(applying)
            .on_change(view_value_cb(cx, move |view: &mut SettingsWindowView, _: bool, _, cx| {
                if view.state.ai_privacy_applying {
                    return;
                }
                apply(view);
                view.state.ai_privacy_applied = false;
                cx.notify();
            }))
    };
    let row = |label: &str,
               description: Option<&str>,
               control: NcSwitch,
               divider: bool|
     -> Div {
        div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .py(px(13.5))
            .when(divider, |row| row.border_t_1().border_color(tokens.border))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tokens.foreground)
                            .child(label.to_owned()),
                    )
                    .when_some(description, |column, description| {
                        column.child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .text_color(tokens.muted_foreground)
                                .child(description.to_owned()),
                        )
                    }),
            )
            .child(control)
    };
    Some(
        NcDialog::new("ai-privacy-dialog", messages.text("ai.privacy.title"), &ui)
            .backdrop_alpha(0.)
            .width(672.)
            .radius(DIALOG_RADIUS)
            .header_padding(24., 48., 16., 24.)
            .title_font_size(18.)
            .title_line_height(24.75)
            .track_body_scroll(&scroll.body)
            .content_padding(0., 34., 24., 24.)
            .content_gap(16.)
            .footer_padding(16., 24., 16., 24.)
            .footer_border(tokens.border)
            .close_button(16., 16., 24.)
            .hide_close_button(applying)
            .dismiss_on_backdrop(!applying)
            .dismiss_on_escape(false)
            .on_backdrop(cx.listener(|view, _, w, cx| request_dismiss(view, w, cx)))
            .confirm_keyboard(&close, cx.listener(move |view, event: &KeyDownEvent, w, cx| {
                let key = &event.keystroke;
                let focused = order.iter().position(|h| h.is_focused(w));
                match key.key.as_str() {
                    "escape" | "tab" | "enter" | "space" if applying => {}
                    "enter" | "space" if focused == Some(4) || focused == Some(order.len() - 1) => {
                        discard(view, w, cx);
                        cx.notify();
                    }
                    "enter" | "space" if !apply_disabled && focused == Some(5) => {
                        apply(view, w, cx);
                        cx.notify();
                    }
                    "escape" => request_dismiss(view, w, cx),
                    "tab" if !key.modifiers.control && !key.modifiers.alt && !key.modifiers.platform => {
                        // The alert sits between the last textarea and Cancel, outside the tab cycle.
                        let back = key.modifiers.shift;
                        let next = match focused {
                            Some(i) if back => (i + order.len() - 1) % order.len(),
                            Some(i) => (i + 1) % order.len(),
                            None if back => 3,
                            None => 4,
                        };
                        order[next].focus(w, cx);
                        tab_scroll.reveal(next);
                        w.refresh();
                    }
                    _ => return,
                }
                cx.stop_propagation();
                w.prevent_default();
            }))
            .on_dismiss(move |window, cx| {
                entity.update(cx, |view, cx| {
                    discard(view, window, cx);
                    cx.notify();
                });
            })
            .child(paragraph(&tokens, messages.text("ai.privacy.description")))
            .child(paragraph(&tokens, messages.text("ai.privacy.boundary")))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .on_children_prepainted(move |bounds, _, _| {
                        for (i, row) in bounds.into_iter().take(2).enumerate() {
                            toggle_scroll.record(i, row);
                        }
                    })
                    .child(row(
                        messages.text("ai.privacy.enable"),
                        None,
                        switch("ai-privacy-enabled", view.state.ai_privacy_draft_enabled, |view| {
                            view.state.ai_privacy_draft_enabled = !view.state.ai_privacy_draft_enabled;
                        }).labelled_focus(enable, messages.text("ai.privacy.enable").to_owned()),
                        false,
                    ))
                    .child(row(
                        messages.text("ai.privacy.privateIps"),
                        Some(messages.text("ai.privacy.privateIps.description")),
                        switch(
                            "ai-privacy-private-ips",
                            view.state.ai_privacy_draft_private_ips,
                            |view| {
                                view.state.ai_privacy_draft_private_ips =
                                    !view.state.ai_privacy_draft_private_ips;
                            },
                        ).labelled_focus(private, messages.text("ai.privacy.privateIps").to_owned()),
                        true,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(resizable_textarea(
                        window,
                        cx,
                        &tokens,
                        &ui,
                        "ai-privacy-cidrs",
                        "ai-privacy-cidrs-resize",
                        &scroll,
                        2,
                        messages.text("ai.privacy.cidrs"),
                        messages.text("ai.privacy.cidrs.description"),
                        &cidrs,
                        applying,
                    ))
                    .child(resizable_textarea(
                        window,
                        cx,
                        &tokens,
                        &ui,
                        "ai-privacy-patterns",
                        "ai-privacy-patterns-resize",
                        &scroll,
                        3,
                        messages.text("ai.privacy.patterns"),
                        messages.text("ai.privacy.patterns.description"),
                        &patterns,
                        applying,
                    ))
                    .child(paragraph(&tokens, messages.text("ai.privacy.connectionScope")))
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .text_color(ui.amber())
                            .debug_selector(|| "ai-privacy-reconnect".to_string())
                            .child(messages.text("ai.privacy.reconnect")),
                    ),
            )
            .footer(
                div().flex().flex_col().gap(px(8.)).children(alerts).child(
                div()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .items_center()
                    .gap(px(16.))
                    .when(dirty, |row| {
                        row.child(
                            div()
                                .mr_auto()
                                .text_size(px(12.))
                                .text_color(tokens.muted_foreground)
                                .child(messages.text("ai.toolSettings.unsaved")),
                        )
                    })
                    .child(
                        NcButton::new("ai-privacy-cancel", &ui)
                            .accessibility_label(messages.text("common.cancel"))
                            .track_focus(&cancel)
                            .variant(NcButtonVariant::Outline)
                            .disabled(applying)
                            .label(messages.text("common.cancel"))
                            .on_click(cx.listener(|view, _, window, cx| {
                                discard(view, window, cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        NcButton::new("ai-privacy-apply", &ui)
                            .accessibility_label(apply_label)
                            .track_focus(&submit)
                            .disabled(apply_disabled)
                            .label(apply_label)
                            .on_click(cx.listener(|view, _, window, cx| {
                                apply(view, window, cx);
                                cx.notify();
                            })),
                    ),
                ),
            )
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn draft_lines_follow_the_reference_split_and_trim_rules() {
        let cidrs: Vec<String> = lines("192.0.2.0/24\r\n  2001:db8::/32  \n\n")
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect();
        assert_eq!(cidrs, vec!["192.0.2.0/24", "2001:db8::/32"]);
        let patterns: Vec<String> = lines(" INTERNAL_[A-Z0-9]+ \n   \nregion-[a-z]+")
            .filter(|line| !line.trim().is_empty())
            .map(str::to_owned)
            .collect();
        assert_eq!(patterns, vec![" INTERNAL_[A-Z0-9]+ ", "region-[a-z]+"]);
    }
}
