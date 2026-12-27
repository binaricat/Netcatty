//! Settings > AI > Safety > Permission memory (`PermissionGrantsSettings.tsx`,
//! `useAIPermissionGrantsState.ts`).
//!
//! Rules live in `ai-permission-grants.json` beside `settings.json`, the same file the chat
//! matcher reads. Every edit is written at once, the process-wide active set follows it, and
//! the window reloads when the chat adds a rule while it is open.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
#[cfg(not(test))]
use std::time::Duration;
use std::time::{Instant, SystemTime};

use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_transport::ai::permission_grants::{
    capability_supports_command_pattern_grant, configure_permission_grants_dir,
    export_permission_grants, get_active_permission_grants, list_grantable_capability_ids,
    migrate_legacy_grants, new_grant_rule, permission_grants_file_path, read_permission_grants_file,
    sanitize_permission_grants, save_permission_grants_if_unchanged, set_active_permission_grants,
};
use netcatty_ui::i18n::Messages;
use netcatty_forms::{NcInput, NcInputSize};
use netcatty_ui::prelude::*;
use netcatty_ui::tokens::RADIUS_LG;
use crate::theme::NetcattyTokens;
use serde_json::Value;

use crate::chrome::settings::sections::{
    SelectLayout, render_settings_select, setting_card,
};
use crate::chrome::settings::{AiSubTab, SettingsState, SettingsTab, SettingsWindowView};
use crate::runtime::settings_runtime::SettingsRuntime;
use crate::ui_bridge::{UiInputRegistry, to_ui_tokens};

const LEGACY_STORAGE_KEY: &str = "netcatty_ai_permission_grants_v1";
const INPUT_PREFIX: &str = "settings.ai.grant.";
const EXPORT_FILE_NAME: &str = "netcatty-permission-grants.json";
const DEFAULT_CAPABILITY: &str = "terminal.execute";
const ALLOW_HOST_SCOPE: &str = "*";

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

#[derive(Clone, Copy)]
enum GrantField {
    Command,
    Note,
}

impl GrantField {
    fn key(self) -> &'static str {
        match self {
            Self::Command => "command",
            Self::Note => "note",
        }
    }
}

fn file_stamp(path: &Path) -> Option<FileStamp> {
    let metadata = std::fs::metadata(path).ok()?;
    Some((metadata.modified().ok()?, metadata.len()))
}

fn profile_dir(view: &SettingsWindowView) -> Option<PathBuf> {
    view.settings_runtime.as_ref().map(|sr| sr.root_dir().to_path_buf())
}

pub(super) fn hydrate(state: &mut SettingsState, sr: &SettingsRuntime) {
    let root = sr.root_dir();
    let path = permission_grants_file_path(root);
    if let Some(legacy) = sr.local_ui::<Value>(LEGACY_STORAGE_KEY) {
        if let Err(error) = migrate_legacy_grants(&path, &sanitize_permission_grants(&legacy)) {
            state.ai_grant_error = Some(error.to_string());
        }
    }
    state.ai_grant_stamp = file_stamp(&path);
    configure_permission_grants_dir(Some(root.to_path_buf()));
    state.ai_grants = get_active_permission_grants();
    state.ai_grant_base = state.ai_grants.clone();
}

/// Reload when another writer (the chat approval path) changed the rules file.
pub(super) fn sync_from_disk(
    view: &mut SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    let visible =
        view.active_tab == SettingsTab::Ai && view.state.ai_sub_tab == AiSubTab::Safety;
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
    let Some(root) = profile_dir(view) else {
        return;
    };
    let current = file_stamp(&permission_grants_file_path(&root));
    if current == view.state.ai_grant_stamp {
        return;
    }
    view.state.ai_grant_stamp = current;
    if view.open_select_id.as_deref().is_some_and(|id| id.starts_with("settings-ai-grant-capability-")) {
        view.open_select_id = None;
        view.state.ai_grant_error = Some(Messages::current(cx).text("ai.safety.grants.conflict").to_string());
    }
    configure_permission_grants_dir(Some(root));
    view.state.ai_grants = get_active_permission_grants();
    view.state.ai_grant_base = view.state.ai_grants.clone();
    forget_inputs(window, cx);
}

fn forget_inputs(window: &Window, cx: &mut App) {
    UiInputRegistry::forget_prefix(window.window_handle().window_id(), INPUT_PREFIX, cx);
}

/// Persist the current rule list. Edits made while typing use this path so focus survives.
fn save(view: &mut SettingsWindowView, window_id: gpui_kit::WindowId, cx: &mut App) {
    let Some(root) = profile_dir(view) else {
        set_active_permission_grants(view.state.ai_grants.clone());
        return;
    };
    let path = permission_grants_file_path(&root);
    match save_permission_grants_if_unchanged(&path, &view.state.ai_grant_base, &view.state.ai_grants) {
        Ok(()) => {
            view.state.ai_grant_base = view.state.ai_grants.clone();
            view.state.ai_grant_error = None;
            view.state.ai_grant_stamp = file_stamp(&path);
        }
        Err(error) => {
            UiInputRegistry::forget_prefix(window_id, INPUT_PREFIX, cx);
            view.state.ai_grant_stamp = file_stamp(&path);
            view.state.ai_grants = read_permission_grants_file(&path);
            view.state.ai_grant_base = view.state.ai_grants.clone();
            view.state.ai_grant_error = Some(if error.kind() == std::io::ErrorKind::WouldBlock {
                Messages::current(cx).text("ai.safety.grants.conflict").to_string()
            } else {
                error.to_string()
            });
        }
    }
}

/// Persist a structural change (add, remove, capability, import) and re-seed the row inputs.
fn commit(view: &mut SettingsWindowView, window: &mut Window, cx: &mut Context<SettingsWindowView>) {
    save(view, window.window_handle().window_id(), cx);
    forget_inputs(window, cx);
    cx.notify();
}

fn can_edit_row(view: &mut SettingsWindowView, row: usize, cx: &App) -> bool {
    if row >= view.state.ai_grants.len() || profile_dir(view).is_some_and(|root| {
        file_stamp(&permission_grants_file_path(&root)) != view.state.ai_grant_stamp
    }) {
        view.state.ai_grant_error = Some(Messages::current(cx).text("ai.safety.grants.conflict").to_string());
        return false;
    }
    true
}

fn edit_field(view: &mut SettingsWindowView, row: usize, field: GrantField, text: &str,
    window_id: gpui_kit::WindowId, cx: &mut App) {
    if !can_edit_row(view, row, cx) {
        return;
    }
    let rule_id = view.state.ai_grants[row].id.clone();
    let trimmed = text.trim();
    // Unlike Electron, never propagate permission changes to a duplicate ID on another host.
    if matches!(field, GrantField::Command) {
        view.state.ai_grants[row].command_pattern = (!trimmed.is_empty()).then(|| trimmed.to_owned());
        save(view, window_id, cx);
        return;
    }
    for (index, rule) in view.state.ai_grants.iter_mut().enumerate() {
        if rule.id != rule_id {
            continue;
        }
        rule.note = (!trimmed.is_empty()).then(|| trimmed.to_owned());
        if index != row {
            UiInputRegistry::forget_prefix(window_id, &format!("{INPUT_PREFIX}{index}.{}", field.key()), cx);
        }
    }
    save(view, window_id, cx);
}

fn set_capability(
    view: &mut SettingsWindowView,
    row: usize,
    capability_id: &str,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    if !can_edit_row(view, row, cx) {
        return;
    }
    let rule = &mut view.state.ai_grants[row];
    rule.capability_id = capability_id.to_owned();
    if !capability_supports_command_pattern_grant(capability_id) {
        rule.command_pattern = None;
    }
    commit(view, window, cx);
}

fn add_rule(view: &mut SettingsWindowView, window: &mut Window, cx: &mut Context<SettingsWindowView>) {
    let capability = list_grantable_capability_ids()
        .first()
        .map(String::as_str)
        .unwrap_or(DEFAULT_CAPABILITY);
    let created_at = chrono::Utc::now().timestamp_millis();
    view.state.ai_grants.push(new_grant_rule(capability, created_at));
    commit(view, window, cx);
}

fn remove_rule(view: &mut SettingsWindowView, rule_id: &str, window: &mut Window, cx: &mut Context<SettingsWindowView>) {
    view.state.ai_grants.retain(|rule| rule.id != rule_id);
    commit(view, window, cx);
}

fn apply_import(
    view: &mut SettingsWindowView,
    text: &str,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    match serde_json::from_str::<Value>(text) {
        Ok(value) => {
            view.state.ai_grants = sanitize_permission_grants(&value);
            commit(view, window, cx);
        }
        Err(error) => {
            view.state.ai_grant_error = Some(error.to_string());
            cx.notify();
        }
    }
}

fn grant_input(
    owner: &Entity<SettingsWindowView>,
    index: usize,
    field: GrantField,
    initial: &str,
    placeholder: &str,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> Entity<gpui_kit::component::input::InputState> {
    let key = format!("{INPUT_PREFIX}{index}.{}", field.key());
    let window_id = window.window_handle().window_id();
    let existed = UiInputRegistry::input(window_id, &key, cx).is_some();
    let input = UiInputRegistry::ensure(&key, initial, placeholder, window, cx);
    if !existed {
        let owner = owner.clone();
        UiInputRegistry::on_input_change(&key, window, cx, move |input, cx| {
            let text = input.read(cx).value().to_string();
            owner.update(cx, |view, cx| {
                edit_field(view, index, field, &text, window_id, cx);
                cx.notify();
            });
        });
    }
    input
}

pub(super) fn render_permission_grants(
    view: &SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> impl IntoElement {
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let labels = Messages::current(cx);
    let owner = cx.entity();
    let grantable = list_grantable_capability_ids();
    let allow_host_label = labels.text("ai.externalMcp.allowHost");

    let action = |id: &'static str, icon, label| {
        NcButton::new(id, &ui)
            .variant(NcButtonVariant::Outline)
            .size(NcButtonSize::DialogSm)
            .font_size(px(12.))
            .icon_size(px(14.))
            .gap_px(px(4.))
            .icon(icon)
            .label(labels.text(label))
    };
    let actions = vec![
        action("ai-grant-add", IconName::Plus, "ai.safety.grants.add")
            .on_click(cx.listener(|view, _, window, cx| add_rule(view, window, cx)))
            .into_any_element(),
        action("ai-grant-export", IconName::Download, "ai.safety.grants.export")
            .on_click(cx.listener(|view, _, _, cx| export_rules(view, cx)))
            .into_any_element(),
        action("ai-grant-import", IconName::Upload, "ai.safety.grants.import")
            .on_click(cx.listener(|_, _, window, cx| import_rules(window, cx)))
            .into_any_element(),
    ];
    let header = div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(div().text_size(px(14.)).line_height(px(20.)).font_weight(FontWeight::MEDIUM).child(labels.text("ai.safety.grants.heading")))
                .child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .text_color(tokens.muted_foreground)
                        .child(labels.text("ai.safety.grants.description")),
                ),
        )
        .child(div().flex().flex_wrap().items_center().gap(px(6.)).children(actions));

    let mut body = vec![header.into_any_element()];
    if let Some(error) = &view.state.ai_grant_error {
        body.push(
            div()
                .text_size(px(11.))
                .text_color(tokens.destructive)
                .child(error.clone())
                .into_any_element(),
        );
    }

    if view.state.ai_grants.is_empty() {
        body.push(
            div()
                .id("settings-ai-grant-empty")
                .debug_selector(|| "settings-ai-grant-empty".to_string())
                .py(px(24.))
                .w_full()
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(tokens.muted_foreground)
                .text_center()
                .border_1()
                .border_dashed()
                .border_color(tokens.border.alpha(0.5))
                .rounded(px(RADIUS_LG))
                .child(labels.text("ai.safety.grants.empty"))
                .into_any_element(),
        );
    } else {
        let mut rows = vec![
            table_row(&tokens, true)
                .child(
                    table_cell(0.28).debug_selector(|| "settings-ai-grant-header-capability".into())
                        .truncate().child(labels.text("ai.safety.grants.capability")),
                )
                .child(
                    table_cell(0.42).debug_selector(|| "settings-ai-grant-header-command".into())
                        .truncate().child(labels.text("ai.safety.grants.commandPattern")),
                )
                .child(
                    table_cell(0.24).debug_selector(|| "settings-ai-grant-header-note".into())
                        .truncate().child(labels.text("ai.safety.grants.note")),
                )
                .child(table_cell(0.06).px(px(4.)).debug_selector(|| "settings-ai-grant-header-actions".into()))
                .into_any_element(),
        ];
        for (index, grant) in view.state.ai_grants.iter().enumerate() {
            let rule_id = grant.id.clone();
            let supports_command = capability_supports_command_pattern_grant(&grant.capability_id);

            let mut options: Vec<NcSelectOption> = grantable
                .iter()
                .map(|id| NcSelectOption::new(id.clone(), grant_option_label(id, allow_host_label)))
                .collect();
            if !grantable.contains(&grant.capability_id) {
                options.insert(0, NcSelectOption::new(grant.capability_id.clone(), grant_option_label(&grant.capability_id, allow_host_label)));
            }
            let capability = render_settings_select(
                &format!("settings-ai-grant-capability-{index}"),
                view,
                &tokens,
                grant.capability_id.clone().into(),
                grant_option_label(&grant.capability_id, allow_host_label).into(),
                options,
                SelectLayout::TableCell,
                None,
                move |view, value, window, cx| {
                    set_capability(view, index, value.as_ref(), window, cx)
                },
                cx,
            );

            let mut capability_cell = table_cell(0.28)
                .debug_selector(|| format!("settings-ai-grant-{index}-capability"))
                .child(capability);
            if let Some(scope) = grant.session_pattern.strip_prefix("host:") {
                let target = grant.note.clone().unwrap_or_else(|| scope.to_owned());
                capability_cell = capability_cell.child(
                    div()
                        .mt(px(4.))
                        .truncate()
                        .text_size(px(10.))
                        .text_color(tokens.muted_foreground)
                        .child(format!("{}: {target}", labels.text("ai.chat.targetLabel"))),
                );
            }

            let command_cell = if supports_command {
                let input = grant_input(
                    &owner,
                    index,
                    GrantField::Command,
                    grant.command_pattern.as_deref().unwrap_or(""),
                    "lscpu *",
                    window,
                    cx,
                );
                div().w_full().min_w_0().child(NcInput::new(&input, &ui).size(NcInputSize::Compact).height(px(28.)).padding_x(px(8.)).monospace(true))
            } else {
                div().text_xs().text_color(tokens.muted_foreground).px(px(4.)).child("—")
            };
            let command_cell = table_cell(0.42)
                .debug_selector(|| format!("settings-ai-grant-{index}-command"))
                .child(command_cell);

            let note = grant_input(
                &owner,
                index,
                GrantField::Note,
                grant.note.as_deref().unwrap_or(""),
                "",
                window,
                cx,
            );
            let remove_label = labels.text("ai.safety.grants.remove");
            let remove_id = rule_id.clone();
            let remove = div()
                .id(SharedString::from(format!("ai-grant-remove-{index}")))
                .child(
                    NcButton::new(SharedString::from(format!("ai-grant-delete-{index}")), &ui)
                        .variant(NcButtonVariant::Ghost)
                        .size(NcButtonSize::IconXs)
                        .icon_size(px(14.))
                        .icon(IconName::Trash)
                        .on_click(cx.listener(move |view, _, window, cx| {
                            remove_rule(view, &remove_id, window, cx)
                        })),
                )
                .tooltip(move |window, cx| Tooltip::new(remove_label).build(window, cx));

            rows.push(
                table_row(&tokens, false)
                    .when(index + 1 < view.state.ai_grants.len(), |row| row.border_b_1().border_color(tokens.border.alpha(0.6)))
                    .child(capability_cell)
                    .child(command_cell)
                    .child(table_cell(0.24).debug_selector(|| format!("settings-ai-grant-{index}-note"))
                        .child(NcInput::new(&note, &ui).size(NcInputSize::Compact).height(px(28.)).padding_x(px(8.))))
                    .child(table_cell(0.06).debug_selector(|| format!("settings-ai-grant-{index}-actions"))
                        .px(px(4.)).flex().justify_center().child(remove))
                    .into_any_element(),
            );
        }
        body.push(
            div()
                .id("settings-ai-grant-table")
                .debug_selector(|| "settings-ai-grant-table".to_string())
                .w_full()
                .max_w_full()
                .min_w_0()
                .overflow_x_scroll()
                .rounded(px(RADIUS_LG))
                .border_1()
                .border_color(tokens.border.alpha(0.4))
                .bg(tokens.card)
                .children(rows)
                .into_any_element(),
        );
    }

    let content = div().flex().flex_col().min_w_0().max_w_full()
        .py(px(16.)).gap(px(12.)).children(body);
    let section = div().w_full().flex().flex_col().gap(px(8.))
        .child(super::sections::section_header(&tokens, labels.text("ai.safety.grants.title")).min_h(px(32.)))
        .child(setting_card(&tokens, vec![content.into_any_element()]));
    super::keyboard::settings_anchor(
        section.id("ai-safety-grants"), "ai-safety-grants",
        view.focus_handle.clone(), view, &tokens, cx,
    )
}

fn grant_option_label(capability_id: &str, allow_host_label: &str) -> String {
    if capability_id == ALLOW_HOST_SCOPE {
        allow_host_label.to_owned()
    } else {
        capability_id.to_owned()
    }
}

fn table_row(tokens: &NetcattyTokens, header: bool) -> Div {
    let row = div()
        .w_full()
        .flex()
        .flex_row()
        .items_center();
    if header {
        row.border_b_1().border_color(tokens.border).bg(tokens.muted.alpha(0.5))
            .text_size(px(12.)).line_height(px(16.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(tokens.muted_foreground)
    } else {
        row.hover(|style| style.bg(tokens.muted.alpha(0.2)))
    }
}

fn table_cell(fraction: f32) -> Div {
    div().w(relative(fraction)).flex_shrink_0().min_w_0().p(px(8.))
}

fn export_rules(view: &mut SettingsWindowView, cx: &mut Context<SettingsWindowView>) {
    let payload = export_permission_grants(&view.state.ai_grants);
    let dir = dirs::download_dir().or_else(dirs::home_dir).unwrap_or_else(|| PathBuf::from("."));
    let picker = cx.prompt_for_new_path(&dir, Some(EXPORT_FILE_NAME));
    cx.spawn(async move |this, cx| {
        let Ok(Ok(Some(path))) = picker.await else {
            return;
        };
        let result = std::fs::write(path, payload);
        let _ = this.update(cx, |view, cx| {
            view.state.ai_grant_error = result.err().map(|error| error.to_string());
            cx.notify();
        });
    })
    .detach();
}

fn import_rules(window: &mut Window, cx: &mut Context<SettingsWindowView>) {
    let picker = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: None,
    });
    cx.spawn_in(window, async move |this, cx| {
        let Ok(Ok(Some(paths))) = picker.await else {
            return;
        };
        let Some(path) = paths.into_iter().next() else {
            return;
        };
        let text = std::fs::read_to_string(&path).map_err(|error| error.to_string());
        let _ = this.update_in(cx, |view, window, cx| match text {
            Ok(text) => apply_import(view, &text, window, cx),
            Err(error) => {
                view.state.ai_grant_error = Some(error);
                cx.notify();
            }
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn grant_option_label_shows_host_scope_in_the_app_language() {
        assert_eq!(grant_option_label("*", "This server"), "This server");
        assert_eq!(grant_option_label("sftp.read", "This server"), "sftp.read");
    }

    #[::core::prelude::v1::test]
    fn read_back_of_exported_rules_matches_the_saved_list() {
        let rules = sanitize_permission_grants(&serde_json::json!([
            {"id":"g1","capabilityId":"terminal.execute","sessionPattern":"*","commandPattern":"ls *","createdAt":1},
            {"id":"g2","capabilityId":"sftp.read","sessionPattern":"host:h1","note":"  backup  ","createdAt":2}
        ]));
        let dir = tempfile::tempdir().unwrap();
        let path = permission_grants_file_path(dir.path());
        netcatty_transport::ai::permission_grants::write_permission_grants_file(&path, &rules).unwrap();
        let reloaded = read_permission_grants_file(&path);
        assert_eq!(reloaded, rules);
        let exported = export_permission_grants(&reloaded);
        assert_eq!(sanitize_permission_grants(&serde_json::from_str(&exported).unwrap()), rules);
        assert_eq!(rules[1].note.as_deref(), Some("backup"));
    }
}
