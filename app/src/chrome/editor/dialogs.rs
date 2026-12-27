//! Editor modal dialogs ported from official Netcatty:
//! - `components/editor/UnsavedChangesDialog.tsx` (`sftp-117..sftp-125`)
//! - `components/FileOpenerDialog.tsx` (`sftp-001..sftp-014`)
//! - `components/TextEditorModal.tsx` (`sftp-015..sftp-030`)

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_ui::prelude::{
    NcButton, NcButtonSize, NcButtonVariant, RADIUS_LG, RADIUS_MD, RADIUS_SM, RADIUS_XL, UiTokens, Z_DIALOG,
};

use super::file_utils::{
    FileOpenerType, SystemAppInfo, get_file_extension, has_file_extension, is_known_binary_file,
};
use crate::theme::NetcattyTokens;
use netcatty_ui::i18n::Messages;
use crate::ui_bridge::to_ui_tokens;

// ---------------------------------------------------------------------------
// UnsavedChangesDialog (`components/editor/UnsavedChangesDialog.tsx`)
// ---------------------------------------------------------------------------

/// Official `UnsavedChoice` (`UnsavedChangesDialog.tsx:13`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnsavedChoice {
    Save,
    Discard,
    Cancel,
}

/// What close operation is awaiting the user's `UnsavedChangesDialog` choice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PendingCloseTarget {
    /// Closing `TextEditorModal`.
    Modal,
    /// Closing a single in-app `EditorTab`.
    Tab(String),
    ReloadTab(String),
    /// Closing all open tabs sequentially.
    AllTabs { remaining_tab_ids: Vec<String> },
    /// Closing a single detached `EditorWindowPage` tab.
    DetachedTab(String),
    /// Closing all dirty tabs owned by an SFTP session/tab (`confirmCloseByOwner`).
    OwnedBySftp {
        session_id: Option<String>,
        sftp_tab_id: Option<String>,
        remaining_tab_ids: Vec<String>,
    },
}

impl PendingCloseTarget {
    pub(crate) fn current_tab_id(&self) -> Option<&str> {
        match self {
            Self::Tab(id) | Self::DetachedTab(id) | Self::ReloadTab(id) => Some(id),
            Self::OwnedBySftp { remaining_tab_ids, .. } | Self::AllTabs { remaining_tab_ids } => {
                remaining_tab_ids.first().map(String::as_str)
            }
            Self::Modal => None,
        }
    }
}

/// Active pending unsaved-changes confirmation prompt (`UnsavedChangesDialog.tsx:15-18`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingUnsavedPrompt {
    pub id: u64,
    pub file_name: String,
    pub target: PendingCloseTarget,
}

/// Re-entrance-safe prompt manager matching `UnsavedChangesProvider`
/// (`UnsavedChangesDialog.tsx:24-64`):
/// - Opening a new prompt while one is pending resolves the prior one as `Cancel`
///   (recorded in `cancelled_prior_ids` so callers never hang).
/// - Resolving with a choice clears `pending` and closes the dialog.
/// - Backdrop click / Esc / unmount always resolve as `Cancel` (never discards).
#[derive(Debug, Clone, Default)]
pub struct UnsavedChangesPromptState {
    pub pending: Option<PendingUnsavedPrompt>,
    next_id: u64,
    pub cancelled_prior_ids: Vec<u64>,
}

impl UnsavedChangesPromptState {
    pub fn is_open(&self) -> bool {
        self.pending.is_some()
    }

    /// Open a prompt for `file_name`. If another prompt is already open, cancels
    /// the prior prompt (`sftp-118`) and returns the cancelled prior prompt if any.
    pub fn open(
        &mut self,
        file_name: impl Into<String>,
        target: PendingCloseTarget,
    ) -> (u64, Option<PendingUnsavedPrompt>) {
        let prior = self.pending.take();
        if let Some(ref p) = prior {
            self.cancelled_prior_ids.push(p.id);
        }
        self.next_id += 1;
        let id = self.next_id;
        self.pending = Some(PendingUnsavedPrompt {
            id,
            file_name: file_name.into(),
            target,
        });
        (id, prior)
    }

    /// Resolve and dismiss the active prompt (`sftp-124`).
    pub fn resolve(&mut self, choice: UnsavedChoice) -> Option<(PendingUnsavedPrompt, UnsavedChoice)> {
        self.pending.take().map(|p| (p, choice))
    }

    /// Unmount / teardown cleanup resolves any pending prompt as `Cancel` (`sftp-120`).
    pub fn cancel_on_unmount(&mut self) -> Option<PendingUnsavedPrompt> {
        let prior = self.pending.take();
        if let Some(ref p) = prior {
            self.cancelled_prior_ids.push(p.id);
        }
        prior
    }
}

mod unsaved;
pub use unsaved::render_unsaved_changes_dialog;

// ---------------------------------------------------------------------------
// FileOpenerDialog (`components/FileOpenerDialog.tsx`, `sftp-001..sftp-014`)
// ---------------------------------------------------------------------------

/// Actions emitted by `FileOpenerDialog`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileOpenerAction {
    ToggleRememberChoice,
    SelectBuiltinEditor,
    RequestSelectSystemApp,
    CompleteSystemAppSelection(u64, Option<SystemAppInfo>),
    Close,
}

/// Result produced when the user finishes choosing an opener.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileOpenerSelection {
    pub file_name: String,
    pub full_path: String,
    pub session_id: String,
    pub host_label: String,
    pub extension: String,
    pub opener_type: FileOpenerType,
    pub remember_choice: bool,
    pub system_app: Option<SystemAppInfo>,
}

/// Modal dialog state for choosing how to open an SFTP file
/// (`components/FileOpenerDialog.tsx:20-61`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileOpenerDialogState {
    pub file_name: String,
    pub full_path: String,
    pub session_id: String,
    pub host_label: String,
    pub remember_choice: bool,
    pub(crate) pending_picker: Option<u64>,
    focus: std::cell::OnceCell<[FocusHandle; 5]>,
}

impl FileOpenerDialogState {
    /// Open dialog for a file; resets `remember_choice` to `has_file_extension(file_name)`
    /// (`sftp-001`: true for `foo.txt`, false for dotfiles like `.git` or extensionless files).
    pub fn open(
        file_name: impl Into<String>,
        full_path: impl Into<String>,
        session_id: impl Into<String>,
        host_label: impl Into<String>,
    ) -> Self {
        let file_name = file_name.into();
        let remember_choice = has_file_extension(&file_name);
        Self {
            file_name,
            full_path: full_path.into(),
            session_id: session_id.into(),
            host_label: host_label.into(),
            remember_choice,
            pending_picker: None,
            focus: Default::default(),
        }
    }

    pub fn extension(&self) -> String {
        get_file_extension(&self.file_name)
    }

    /// True unless the file matches `BINARY_EXTENSIONS` (`sftp-002`, `sftp-012`).
    pub fn can_edit(&self) -> bool {
        !is_known_binary_file(&self.file_name)
    }

    /// Display extension for the remember-choice checkbox (`sftp-002`).
    pub fn display_extension(&self, messages: Messages) -> String {
        let ext = self.extension();
        if ext == "file" {
            messages.text("sftp.opener.noExtension").to_owned()
        } else {
            format!(".{ext}")
        }
    }

    /// `Dialog onOpenChange`: blocks dismissing while `is_selecting_app` is true (`sftp-005`).
    pub fn can_dismiss(&self) -> bool {
        self.pending_picker.is_none()
    }

    pub fn build_selection(
        &self,
        opener_type: FileOpenerType,
        system_app: Option<SystemAppInfo>,
    ) -> FileOpenerSelection {
        FileOpenerSelection {
            file_name: self.file_name.clone(),
            full_path: self.full_path.clone(),
            session_id: self.session_id.clone(),
            host_label: self.host_label.clone(),
            extension: self.extension(),
            opener_type,
            remember_choice: self.remember_choice,
            system_app,
        }
    }
}

const OPENER_KEYS: &str = "NetcattyFileOpener";
struct OpenerBindings;
impl Global for OpenerBindings {}

#[derive(IntoElement)]
struct OpenerFocus {
    controls: [FocusHandle; 5],
    first: usize,
}

impl RenderOnce for OpenerFocus {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if !cx.has_global::<OpenerBindings>() {
            cx.bind_keys(["tab", "shift-tab", "space", "enter", "escape"]
                .map(|key| KeyBinding::new(key, NoAction, Some(OPENER_KEYS))));
            cx.set_global(OpenerBindings);
        }
        window.use_keyed_state("editor-opener-focus", cx, |window, cx| {
            let previous = window.focused(cx);
            self.controls[self.first].focus(window, cx);
            cx.on_release_in(window, move |controls: &mut [FocusHandle; 5], window, cx| {
                if let Some(previous) = previous {
                    if previous.is_rendered(window) && (window.focused(cx).is_none()
                        || controls.iter().any(|f| f.is_focused(window))) {
                        previous.focus(window, cx);
                    }
                }
            }).detach();
            self.controls
        });
        div().absolute().size_0()
    }
}

/// Render `FileOpenerDialog` (`components/FileOpenerDialog.tsx`) inside the shared `DialogContent`
/// (`components/ui/dialog.tsx`):
/// - No backdrop tint: Electron's `DialogOverlay` has no background (`sftp-005`)
/// - `w-full max-w-lg sm:max-w-[400px] sm:rounded-lg` with the Electron box shadow (`sftp-006`)
/// - Close X absolute at `right-4 top-4`, `p-1`, 16px icon
/// - Built-in Editor (`canEdit`) and Choose Application: `h-12 justify-start gap-3 px-4`, 18px icon (`sftp-007`, `sftp-008`)
/// - Remember-choice row: `gap-2 pb-2`, 16px checkbox, `text-sm` label (`sftp-009`, `sftp-013`)
/// - Footer: full-width Cancel below `sm`, right-aligned otherwise (`sftp-010`)
/// - Blocks backdrop/Esc close while `is_selecting_app` is true (`sftp-005`)
pub fn render_file_opener_dialog<V: 'static>(
    tokens: &NetcattyTokens,
    dialog: &FileOpenerDialogState,
    viewport_width: Pixels,
    on_action: impl Fn(&mut V, FileOpenerAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let ui = to_ui_tokens(tokens);
    let narrow = viewport_width < px(640.);
    let can_edit = dialog.can_edit();
    let can_dismiss = dialog.can_dismiss();
    let is_selecting_app = !can_dismiss;
    let remember_choice = dialog.remember_choice;
    let messages = Messages::current(cx);
    let display_ext = dialog.display_extension(messages);
    let remember = messages.format("sftp.opener.setDefault", &[("ext", &display_ext)]);
    let controls = dialog.focus.get_or_init(|| std::array::from_fn(|_| cx.focus_handle()));
    let focus = controls.clone();
    let first = usize::from(!can_edit);

    let on_backdrop = on_action.clone();
    let on_close_x = on_action.clone();
    let on_builtin = on_action.clone();
    let on_system = on_action.clone();
    let on_keyboard = on_action.clone();
    let on_remember = on_action.clone();
    let on_cancel = on_action;
    let weak_cancel = cx.weak_entity();

    let builtin_option = can_edit.then(|| {
        opener_option_button(
            &ui,
            "file-opener-builtin-btn",
            IconName::Pencil,
            messages.text("sftp.opener.builtInEditor"),
            messages.text("sftp.opener.editDescription"),
            &controls[0],
            !is_selecting_app,
            cx.listener(move |view, _, window, cx| {
                cx.stop_propagation();
                on_builtin(view, FileOpenerAction::SelectBuiltinEditor, window, cx);
            }),
        )
    });
    let system_option = opener_option_button(
        &ui,
        "file-opener-system-app-btn",
        IconName::FolderOpen,
        messages.text("sftp.opener.systemApp"),
        messages.text("sftp.opener.systemAppDescription"),
        &controls[1],
        !is_selecting_app,
        cx.listener(move |view, _, window, cx| {
            cx.stop_propagation();
            if !is_selecting_app {
                on_system(view, FileOpenerAction::RequestSelectSystemApp, window, cx);
            }
        }),
    );

    deferred(
        div()
            .id("file-opener-dialog-backdrop")
            .key_context(OPENER_KEYS)
            .child(OpenerFocus { controls: controls.clone(), first })
            .capture_key_down(cx.listener(move |view, ev: &KeyDownEvent, window, cx| {
                let key = &ev.keystroke;
                if key.modifiers.alt || key.modifiers.control || key.modifiers.platform {
                    return;
                }
                // The native picker owns input until it returns. Never send its
                // dismissal keystroke to the SFTP pane beneath this overlay.
                if !matches!(key.key.as_str(), "escape" | "tab" | "space" | "enter") {
                    return;
                }
                cx.stop_propagation();
                window.prevent_default();
                if is_selecting_app {
                    return;
                }
                let current = focus.iter().position(|f| f.is_focused(window)).unwrap_or(first);
                match key.key.as_str() {
                    "escape" => on_keyboard(view, FileOpenerAction::Close, window, cx),
                    "tab" => {
                        let next = if key.modifiers.shift {
                            if current <= first { 4 } else { current - 1 }
                        } else if current == 4 { first } else { current + 1 };
                        focus[next].focus(window, cx);
                    }
                    "space" | "enter" => {
                        if !ev.is_held {
                            let action = match current {
                                0 => FileOpenerAction::SelectBuiltinEditor,
                                1 => FileOpenerAction::RequestSelectSystemApp,
                                2 if key.key == "enter" => return,
                                2 => FileOpenerAction::ToggleRememberChoice,
                                _ => FileOpenerAction::Close,
                            };
                            on_keyboard(view, action, window, cx);
                        }
                    }
                    _ => return,
                }
            }))
            .capture_key_up(|ev, window, cx| {
                if matches!(ev.keystroke.key.as_str(), "space" | "enter") {
                    cx.stop_propagation();
                    window.prevent_default();
                }
            })
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, _, window, cx| {
                    cx.stop_propagation();
                    if can_dismiss {
                        on_backdrop(view, FileOpenerAction::Close, window, cx);
                    }
                }),
            )
            .child(
                div()
                    .id("file-opener-dialog")
                    .debug_selector(|| "file-opener-dialog".into())
                    .role(Role::Dialog)
                    .aria_label(messages.text("sftp.opener.title"))
                    .aria_description(dialog.file_name.clone())
                    .relative()
                    .w_full()
                    .max_w(px(if narrow { 512. } else { 400. }))
                    .px(px(24.0))
                    .pt(px(25.0))
                    .pb(px(23.0))
                    .when(!narrow, |el| el.rounded(px(RADIUS_LG)))
                    .border_1()
                    .border_color(ui.border)
                    .bg(ui.background)
                    .text_color(ui.foreground)
                    .shadow(electron_dialog_shadow())
                    .flex()
                    .flex_col()
                    .gap(px(16.0))
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(|_, _, cx| cx.stop_propagation())
                    // Header: `flex flex-col space-y-1.5`; title `text-lg font-semibold leading-snug`
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .when(narrow, |el| el.text_center())
                            .child(
                                div()
                                    .text_size(px(18.0))
                                    .line_height(px(24.75))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(ui.foreground)
                                    .child(messages.text("sftp.opener.title")),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .truncate()
                                    .whitespace_nowrap()
                                    .text_size(px(14.0))
                                    .line_height(px(20.0))
                                    .text_color(ui.muted_foreground)
                                    .child(dialog.file_name.clone()),
                            ),
                    )
                    // Options: `py-4 space-y-2`
                    .child(
                        div()
                            .w_full()
                            .py(px(16.0))
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .children(builtin_option)
                            .child(system_option),
                    )
                    // Remember choice: `flex items-center gap-2 pb-2`
                    .child(
                        div()
                            .id("file-opener-remember-row")
                            .debug_selector(|| "file-opener-remember-row".into())
                            .track_focus(&controls[2])
                            .role(Role::CheckBox)
                            .aria_label(remember.clone())
                            .aria_toggled(remember_choice.into())
                            .focus_visible(move |s| s.bg(ui.accent))
                            .w_full()
                            .pb(px(8.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .when(can_dismiss, |el| el.cursor_pointer())
                            .on_click(cx.listener(move |view, _, window, cx| {
                                cx.stop_propagation();
                                if is_selecting_app {
                                    return;
                                }
                                on_remember(
                                    view,
                                    FileOpenerAction::ToggleRememberChoice,
                                    window,
                                    cx,
                                );
                            }))
                            .child(
                                div()
                                    .w(px(16.0))
                                    .h(px(16.0))
                                    .rounded(px(RADIUS_SM))
                                    .border_1()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .when(remember_choice, |el| {
                                        el.bg(ui.primary).border_color(ui.primary)
                                    })
                                    .when(!remember_choice, |el| {
                                        el.bg(ui.background).border_color(ui.border)
                                    })
                                    .when(remember_choice, |el| {
                                        el.child(
                                            Icon::new(IconName::Check)
                                                .size(px(12.0))
                                                .text_color(ui.primary_foreground),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .line_height(px(20.0))
                                    .text_color(ui.muted_foreground)
                                    .child(remember),
                            ),
                    )
                    // Footer: `flex-col-reverse sm:flex-row sm:justify-end` (`sftp-010`)
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .when(narrow, |el| el.flex_col_reverse())
                            .when(!narrow, |el| el.flex_row().items_center().justify_end())
                            .child(
                                NcButton::new("file-opener-cancel-btn", &ui)
                                    .variant(NcButtonVariant::Outline)
                                    .size(NcButtonSize::Default)
                                    .when(narrow, |button| button.full_width())
                                    .track_focus(&controls[3])
                                    .accessibility_label(messages.text("common.cancel"))
                                    .label(messages.text("common.cancel"))
                                    .disabled(!can_dismiss)
                                    .on_click(move |_, window, cx| {
                                        if can_dismiss {
                                            let _ = weak_cancel.update(cx, |view, cx| {
                                                on_cancel(
                                                    view,
                                                    FileOpenerAction::Close,
                                                    window,
                                                    cx,
                                                );
                                            });
                                        }
                                    }),
                            ),
                    )
                    // Close X: `absolute right-4 top-4 rounded-md p-1`, icon `h-4 w-4` (`sftp-006`)
                    .child(
                        div()
                            .id("file-opener-close-x")
                            .debug_selector(|| "file-opener-close-x".into())
                            .role(Role::Button)
                            .aria_label(messages.text("common.close"))
                            .track_focus(&controls[4])
                            .focus_visible(move |s| s.bg(ui.accent))
                            .absolute()
                            .top(px(16.0))
                            .right(px(16.0))
                            .w(px(24.0))
                            .h(px(24.0))
                            .rounded(px(RADIUS_MD))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(ui.muted_foreground)
                            .when(can_dismiss, |el| {
                                el.cursor_pointer().hover(move |s| {
                                    s.bg(ui.muted).text_color(ui.foreground)
                                })
                            })
                            .when(!can_dismiss, |el| el.opacity(0.4))
                            .on_click(cx.listener(move |view, _, window, cx| {
                                cx.stop_propagation();
                                if can_dismiss {
                                    on_close_x(view, FileOpenerAction::Close, window, cx);
                                }
                            }))
                            .child(Icon::new(IconName::X).size(px(16.0))),
                    ),
            ),
    )
    .with_priority(Z_DIALOG)
}

/// `Button variant="outline" className="w-full justify-start gap-3 h-12"` with an icon and a
/// two-line label (`text-sm font-medium` title, `text-xs text-muted-foreground` description).
#[allow(clippy::too_many_arguments)]
fn opener_option_button(
    ui: &UiTokens,
    id: &'static str,
    icon: IconName,
    title: &'static str,
    description: &'static str,
    focus: &FocusHandle,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let ui = *ui;
    div()
        .id(id)
        .debug_selector(|| id.to_string())
        .track_focus(focus)
        .role(Role::Button)
        .aria_label(title)
        .aria_description(description)
        .focus_visible(move |s| s.border_color(ui.primary))
        .w_full()
        .h(px(48.0))
        .px(px(16.0))
        .rounded(px(RADIUS_MD))
        .border_1()
        .border_color(ui.input)
        .bg(ui.background)
        .flex()
        .flex_row()
        .items_center()
        .justify_start()
        .gap(px(12.0))
        .when(enabled, |el| {
            el.cursor_pointer()
                .hover(move |s| s.bg(ui.accent).text_color(ui.accent_foreground))
                .on_click(on_click)
        })
        .when(!enabled, |el| el.opacity(0.5))
        .child(Icon::new(icon).size(px(18.0)).text_color(ui.primary))
        .child(
            div()
                .flex()
                .flex_col()
                .text_left()
                .child(
                    div()
                        .text_size(px(14.0))
                        .line_height(px(20.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ui.foreground)
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .line_height(px(16.0))
                        .text_color(ui.muted_foreground)
                        .child(description),
                ),
        )
}

/// `DialogContent` box shadow from `components/ui/dialog.tsx`.
fn electron_dialog_shadow() -> Vec<BoxShadow> {
    vec![
        BoxShadow {
            color: hsla(0.0, 0.0, 0.0, 0.25),
            offset: point(px(0.0), px(25.0)),
            blur_radius: px(50.0),
            spread_radius: px(-12.0),
            inset: false,
        },
        BoxShadow {
            color: hsla(0.0, 0.0, 0.0, 0.15),
            offset: point(px(0.0), px(12.0)),
            blur_radius: px(24.0),
            spread_radius: px(-8.0),
            inset: false,
        },
    ]
}

/// Render the centered `TextEditorModal` dialog shell (`max-w-5xl` = 1024px, `h-[85vh]`,
/// `p-0 gap-0`, `hideCloseButton`, `sftp-023`, `sftp-025`) wrapping any editor pane body.
pub fn render_text_editor_modal_shell<V: 'static>(
    tokens: &NetcattyTokens,
    file_name: &str,
    pane_content: impl IntoElement,
    on_request_close: impl Fn(&mut V, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let ui = to_ui_tokens(tokens);
    let on_backdrop = on_request_close.clone();
    let on_escape = on_request_close;

    deferred(
        div()
            .id("text-editor-modal-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            // Keep 85% relative to the full viewport, not a vertically padded box.
            .px(px(24.0))
            .on_key_down(cx.listener(move |view, ev: &KeyDownEvent, window, cx| {
                if ev.keystroke.key == "escape" {
                    cx.stop_propagation();
                    on_escape(view, window, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, _, window, cx| {
                    cx.stop_propagation();
                    on_backdrop(view, window, cx);
                }),
            )
            .child(
                div()
                    .id("text-editor-modal-content")
                    .role(Role::Dialog)
                    .aria_label(file_name.to_owned())
                    .debug_selector(|| "text-editor-modal-content".into())
                    .w(px(1024.0))
                    .max_w_full()
                    .h(relative(0.85))
                    .rounded(px(RADIUS_XL))
                    .border_1()
                    .border_color(ui.border)
                    .bg(ui.background)
                    .text_color(ui.foreground)
                    .shadow(ui.dialog_shadow())
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(pane_content),
            ),
    )
    .with_priority(Z_DIALOG)
}
