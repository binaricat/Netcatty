use super::*;
use crate::runtime::settings_runtime::skill_catalog::Catalog;
use serde_json::Value;
use std::ops::Range;

#[derive(Clone)]
pub(super) enum Choice {
    Command(&'static str),
    Quick {
        id: String,
        slug: String,
        name: String,
        body: String,
        description: String,
    },
    Skill {
        id: String,
        slug: String,
        name: String,
        description: String,
    },
}
impl Choice {
    pub(super) fn slug(&self) -> &str {
        match self {
            Self::Command(s) => s,
            Self::Quick { slug, .. } | Self::Skill { slug, .. } => slug,
        }
    }
    fn identity(&self) -> (u8, &str) {
        match self {
            Self::Command(name) => (0, name),
            Self::Quick { id, .. } => (1, id),
            Self::Skill { id, .. } => (2, id),
        }
    }

    pub(super) fn name(&self) -> &str {
        match self {
            Self::Quick { name, .. } | Self::Skill { name, .. } => name,
            Self::Command(s) => match *s {
                "compact" => "Compact context",
                "stop" => "Stop",
                "rename" => "Rename chat",
                "chats" => "List chats",
                _ => "Rebind chat",
            },
        }
    }
    fn description<'a>(&'a self, labels: netcatty_ui::i18n::Messages) -> &'a str {
        match self {
            Self::Quick {
                description, body, ..
            } => {
                if description.is_empty() {
                    body
                } else {
                    description
                }
            }
            Self::Skill { description, .. } => description,
            Self::Command(s) => labels.text(match *s {
                "compact" => "ai.chat.slashCompactDesc",
                "stop" => "ai.chat.slashStopDesc",
                "rename" => "ai.chat.slashRenameDesc",
                "chats" => "ai.chat.slashChatsDesc",
                _ => "ai.chat.slashRebindDesc",
            }),
        }
    }
}

#[derive(Clone, Copy)]
enum SlashRow {
    Section(&'static str),
    Item(usize),
}

fn build_rows(items: &[Choice]) -> (Vec<SlashRow>, Vec<usize>) {
    let mut rows = Vec::with_capacity(items.len() + 3);
    let mut item_to_row = Vec::with_capacity(items.len());
    let mut last: Option<u8> = None;
    for (i, item) in items.iter().enumerate() {
        let section = match item {
            Choice::Command(_) => 0u8,
            Choice::Quick { .. } => 1u8,
            Choice::Skill { .. } => 2u8,
        };
        if last != Some(section) {
            let label_key = match section {
                0 => "ai.chat.slashSystemCommands",
                1 => "ai.chat.slashQuickMessages",
                _ => "ai.chat.slashUserSkills",
            };
            rows.push(SlashRow::Section(label_key));
            last = Some(section);
        }
        item_to_row.push(rows.len());
        rows.push(SlashRow::Item(i));
    }
    (rows, item_to_row)
}

pub(super) struct Picker {
    range: Option<Range<usize>>,
    query: String,
    pub(super) items: Vec<Choice>,
    rows: Vec<SlashRow>,
    item_to_row: Vec<usize>,
    quick: Vec<Choice>,
    pub(super) skills: Vec<Choice>,
    skills_loaded_at: Option<Instant>,
    active: usize,
    scroll: ListState,
    pub bounds: Bounds<Pixels>,
}

impl Default for Picker {
    fn default() -> Self {
        Self {
            range: None,
            query: String::new(),
            items: Vec::new(),
            rows: Vec::new(),
            item_to_row: Vec::new(),
            quick: Vec::new(),
            skills: Vec::new(),
            skills_loaded_at: None,
            active: 0,
            scroll: ListState::new(0, ListAlignment::Top, px(280.)),
            bounds: Bounds::default(),
        }
    }
}

fn trigger(text: &str, caret: usize) -> Option<(Range<usize>, String)> {
    let before = text.get(..caret)?;
    let (start, tail) = before.rsplit_once('/')?;
    if !start.is_empty() && !start.chars().last()?.is_whitespace() {
        return None;
    }
    tail.bytes()
        .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        .then(|| (start.len()..caret, tail.to_ascii_lowercase()))
}

pub(super) fn catalog(settings: &SettingsRuntime) -> Vec<Choice> {
    let key = "netcatty_ai_quick_messages_v1";
    let Some(mut raw) = settings
        .settings()
        .ai
        .extras
        .get("quickMessages")
        .cloned()
        .or_else(|| settings.local_ui::<Value>(key))
        .or_else(|| settings.settings().ai.extras.get(key).cloned())
    else {
        return Vec::new();
    };
    if let Some(s) = raw.as_str() {
        raw = serde_json::from_str(s).unwrap_or_default();
    }
    let cleaned = crate::runtime::settings_runtime::chat_preferences::quick_messages(&raw);
    cleaned
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let slug = row["slug"].as_str()?;
            if netcatty_chat_ui::ai::SYSTEM_SLASH_COMMANDS
                .iter()
                .any(|(name, _)| name == &slug)
            {
                return None;
            }
            Some(Choice::Quick {
                id: row["id"].as_str()?.to_owned(),
                slug: slug.to_owned(),
                name: row["name"].as_str()?.to_owned(),
                body: row["content"].as_str()?.to_owned(),
                description: row["description"].as_str().unwrap_or_default().to_owned(),
            })
        })
        .collect()
}

fn choices(cat: &Catalog, quick: &[Choice]) -> Vec<Choice> {
    cat.skills
        .iter()
        .filter(|s| s.warnings.is_empty())
        .filter(|s| {
            !netcatty_chat_ui::ai::SYSTEM_SLASH_COMMANDS
                .iter()
                .any(|(name, _)| *name == s.slug)
                && !quick.iter().any(|q| q.slug() == s.slug)
        })
        .map(|s| Choice::Skill {
            id: format!("skill:{}", s.slug),
            slug: s.slug.clone(),
            name: s.name.clone(),
            description: s.description.clone(),
        })
        .collect()
}

pub(super) fn refresh_skills(rt: &mut LiveAiPanelRuntime, dir: &std::path::Path) {
    // Only a successful scan can invalidate a selection. A temporary read
    // failure still allows explicit selections to reach the prompt fallback.
    let Ok(catalog) = crate::runtime::settings_runtime::skill_catalog::scan(dir) else {
        return;
    };
    apply_catalog(rt, &catalog);
}

fn apply_catalog(rt: &mut LiveAiPanelRuntime, catalog: &Catalog) {
    let ready = catalog.skills.iter().filter(|s| s.warnings.is_empty())
        .map(|s| (s.slug.as_str(), s)).collect::<std::collections::HashMap<_, _>>();
    let refresh = |chip: &mut netcatty_chat_ui::ai::AiSelectedSkillChip| {
        let Some(skill) = ready.get(chip.slug.as_ref()) else { return false };
        chip.name = skill.name.clone().into();
        chip.description = skill.description.clone().into();
        true
    };
    rt.selected_user_skills.retain_mut(refresh);
    for draft in rt.parked_drafts.values_mut() {
        draft.skills.retain_mut(refresh);
    }
    rt.slash.skills = choices(catalog, &rt.slash.quick);
    rt.slash.skills_loaded_at = Some(Instant::now());
}

/// Broadcast only successful settings reloads to panels using the same profile.
/// Picker choices and draft chips never retain SKILL.md instruction bodies.
pub(crate) fn skills_reloaded(catalog: &Catalog, cx: &mut App) {
    let Some(global) = cx.try_global::<AiPanelRuntimeGlobal>() else { return };
    for panel in global.by_terminal.values() {
        let mut rt = panel.lock();
        if rt.plugin.is_some() || rt.settings_dir.as_deref() != catalog.path.parent() { continue; }
        apply_catalog(&mut rt, catalog);
        if rt.active_popover == Some(ActivePopover::Slash) {
            rt.close_popovers();
        }
    }
    cx.refresh_windows();
}

pub(super) fn restore_skills(
    rt: &mut LiveAiPanelRuntime,
    restored: &[String],
    live: Vec<netcatty_chat_ui::ai::AiSelectedSkillChip>,
) {
    for key in restored {
        let option = rt.slash.skills.iter().find(|s| s.slug() == key);
        let name = option.map(|s| s.name()).unwrap_or(key);
        let description = match option {
            Some(Choice::Skill { description, .. }) => description.clone(),
            _ => String::new(),
        };
        rt.add_selected_user_skill(netcatty_chat_ui::ai::AiSelectedSkillChip {
            id: format!("skill:{key}").into(),
            slug: key.clone().into(),
            name: name.to_owned().into(),
            description: description.into(),
        });
    }
    for chip in live {
        rt.add_selected_user_skill(chip);
    }
}

pub(super) fn settings_changed(rt: &mut LiveAiPanelRuntime, settings: &SettingsRuntime) {
    rt.slash.quick = catalog(settings);
    refresh_skills(rt, settings.root_dir());
}

pub(super) fn change(
    rt: &mut LiveAiPanelRuntime,
    agent: AiAgentKind,
    text: &str,
    caret: usize,
    cx: &mut App,
) {
    let Some((range, query)) = trigger(text, caret) else {
        if rt.active_popover == Some(ActivePopover::Slash) {
            rt.close_popovers();
            cx.refresh_windows();
        }
        return;
    };
    show(rt, agent, Some(range), query, cx);
}

pub(super) fn open_menu(
    rt: &mut LiveAiPanelRuntime,
    agent: AiAgentKind,
    key: &str,
    window: &mut Window,
    cx: &mut App,
) {
    let field = UiInputRegistry::ensure_textarea(key, "", "", window, cx);
    let input = field.read(cx);
    let (range, query) = trigger(&input.value(), input.selected_range().start).map_or_else(
        || (None, String::new()),
        |(range, query)| (Some(range), query),
    );
    show(rt, agent, range, query, cx);
    UiInputRegistry::focus(key, window, cx);
}

pub(super) fn filter_items(
    picker: &Picker,
    compact: bool,
    query: &str,
) -> Vec<Choice> {
    netcatty_chat_ui::ai::SYSTEM_SLASH_COMMANDS
        .iter()
        .filter(|(s, _)| *s != "compact" || compact)
        .map(|(s, _)| Choice::Command(s))
        .chain(picker.quick.iter().cloned())
        .chain(picker.skills.iter().cloned())
        .filter(|item| {
            item.slug().starts_with(query) || item.name().to_lowercase().contains(query)
        })
        .collect()
}

fn show(
    rt: &mut LiveAiPanelRuntime,
    agent: AiAgentKind,
    range: Option<Range<usize>>,
    query: String,
    cx: &mut App,
) {
    if rt.slash.skills_loaded_at.is_none_or(|t| t.elapsed().as_secs() >= 60) {
        if let Some(dir) = rt.settings_dir.clone() {
            refresh_skills(rt, &dir);
        }
    }
    let compact = compaction::available(rt, agent);
    let reopened = rt.active_popover != Some(ActivePopover::Slash);
    let picker = &mut rt.slash;
    let items = filter_items(picker, compact, &query);
    let list_changed = !picker
        .items
        .iter()
        .map(Choice::identity)
        .eq(items.iter().map(Choice::identity));
    if reopened || list_changed {
        picker.active = 0;
    }
    if reopened || list_changed || (picker.rows.is_empty() && !items.is_empty()) {
        let (rows, item_to_row) = build_rows(&items);
        picker.scroll.reset_with_uniform_height(rows.len(), px(48.));
        if !rows.is_empty() {
            picker.scroll.scroll_to_reveal_item(0);
        }
        picker.rows = rows;
        picker.item_to_row = item_to_row;
    }
    picker.items = items;
    picker.query = query;
    picker.range = range;
    rt.menu_trigger_bounds = picker.bounds;
    rt.active_popover = Some(ActivePopover::Slash);
    cx.refresh_windows();
}

fn choose(
    index: usize,
    rt: &Arc<Mutex<LiveAiPanelRuntime>>,
    key: &str,
    submit: &ComposerSubmit,
    w: &mut Window,
    cx: &mut App,
) {
        let input_owner = w.window_handle().window_id();
    let (item, range) = {
        let mut p = rt.lock();
        let Some(item) = p.slash.items.get(index).cloned() else {
            return;
        };
        let range = p.slash.range.clone();
        p.close_popovers();
        (item, range)
    };
    let text = UiInputRegistry::value(input_owner, key, cx);
    let (new, send) = match item {
        Choice::Command(cmd @ ("rename" | "rebind")) => {
            let (before, after) = range
                .and_then(|r| Some((text.get(..r.start)?, text.get(r.end..)?)))
                .unwrap_or(("", ""));
            (format!("{before}/{cmd} {after}"), false)
        }
        Choice::Command(cmd) => (format!("/{cmd}"), true),
        Choice::Quick { body, .. } => {
            let (before, after) = range
                .and_then(|r| Some((text.get(..r.start)?, text.get(r.end..)?)))
                .unwrap_or((&text, ""));
            let left = if before.chars().last().is_some_and(|c| !c.is_whitespace()) {
                " "
            } else {
                ""
            };
            let right = if after.chars().next().is_some_and(|c| !c.is_whitespace()) {
                " "
            } else {
                ""
            };
            (format!("{before}{left}{body}{right}{after}"), false)
        }
        Choice::Skill {
            id,
            slug,
            name,
            description,
        } => {
            rt.lock().add_selected_user_skill(
                netcatty_chat_ui::ai::AiSelectedSkillChip {
                    id: id.into(),
                    slug: slug.into(),
                    name: name.into(),
                    description: description.into(),
                },
            );
            let (before, after) = range
                .and_then(|r| Some((text.get(..r.start)?, text.get(r.end..)?)))
                .unwrap_or((&text, ""));
            let trimmed_after = after.trim_start();
            let joined = if before.trim_end().is_empty() {
                trimmed_after.to_owned()
            } else if trimmed_after.is_empty() {
                before.trim_end().to_owned()
            } else {
                format!("{} {trimmed_after}", before.trim_end())
            };
            (joined, false)
        }
    };
    rt.lock().mention.sync_text(&new);
    replace_composer_text(key, &new, w, cx);
    if send {
        submit(w, cx);
    }
    rt.lock().close_popovers();
    cx.refresh_windows();
}

pub(super) fn keydown(
    rt: &Arc<Mutex<LiveAiPanelRuntime>>,
    key: &str,
    submit: &ComposerSubmit,
    action: &str,
    shift: bool,
    w: &mut Window,
    cx: &mut App,
) -> bool {
    let mut panel = rt.lock();
    if panel.active_popover != Some(ActivePopover::Slash) {
        return false;
    }
    let count = panel.slash.items.len();
    let active = panel.slash.active;
    match action {
        "escape" => panel.close_popovers(),
        "down" if count > 0 => {
            let next = (active + 1) % count;
            panel.slash.active = next;
            if let Some(&row_ix) = panel.slash.item_to_row.get(next) {
                if next == count - 1 {
                    panel.slash.scroll.scroll_to_end();
                } else {
                    panel.slash.scroll.scroll_to_reveal_item(row_ix);
                }
            }
        }
        "up" if count > 0 => {
            let next = (active + count - 1) % count;
            panel.slash.active = next;
            if let Some(&row_ix) = panel.slash.item_to_row.get(next) {
                if next == 0 {
                    panel.slash.scroll.scroll_to_reveal_item(0);
                } else if next == count - 1 {
                    panel.slash.scroll.scroll_to_end();
                } else {
                    panel.slash.scroll.scroll_to_reveal_item(row_ix);
                }
            }
        }
        "enter" if !shift => {
            drop(panel);
            w.prevent_default();
            cx.stop_propagation();
            choose(active, rt, key, submit, w, cx);
            return true;
        }
        _ => return false,
    }
    drop(panel);
    w.prevent_default();
    cx.stop_propagation();
    cx.refresh_windows();
    true
}

pub(super) fn menu(
    rt: Arc<Mutex<LiveAiPanelRuntime>>,
    key: String,
    submit: ComposerSubmit,
    t: UiTokens,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let labels = netcatty_ui::i18n::Messages::current(cx);
    let (items, rows, active, bounds, empty, scroll) = {
        let p = rt.lock();
        (
            Rc::new(p.slash.items.clone()),
            Rc::new(p.slash.rows.clone()),
            p.slash.active,
            p.slash.bounds,
            p.slash.quick.is_empty() && p.slash.skills.is_empty(),
            p.slash.scroll.clone(),
        )
    };
    let room = (w.viewport_size().width - bounds.left() - px(12.))
        .min(bounds.size.width)
        .max(px(1.));
    let item_max_w = (room - px(8.)).max(px(1.));
    let mut list = div()
        .id("slash-list")
        .debug_selector(|| "ai-slash-list".into())
        .role(Role::ListBox)
        .aria_label(labels.text("ai.chat.slashCommands"))
        .max_h(px(280.))
        .min_w(room.min(px(200.)))
        .max_w(room)
        .p(px(4.));
    if !rows.is_empty() {
        let list_rt = rt.clone();
        list = list.child(
            gpui_kit::list(scroll, move |row_idx, _, _| match rows[row_idx] {
                SlashRow::Section(label_key) => div()
                    .w_full()
                    .max_w(item_max_w)
                    .px(px(8.))
                    .py(px(4.))
                    .text_size(px(10.))
                    .text_color(t.muted_foreground.alpha(0.4))
                    .child(labels.text(label_key))
                    .into_any_element(),
                SlashRow::Item(i) => {
                    let item = &items[i];
                    let system = matches!(item, Choice::Command(_));
                    let is_skill = matches!(item, Choice::Skill { .. });
                    let rt_click = list_rt.clone();
                    let rt_hover = list_rt.clone();
                    let key = key.clone();
                    let submit = submit.clone();
                    let desc = item.description(labels).to_owned();
                    div()
                        .id(("slash-option", i))
                        .role(Role::ListBoxOption)
                        .aria_selected(i == active)
                        .when(i == active, |row| row.aria_active_descendant())
                        .debug_selector({
                            let slug = item.slug().to_owned();
                            move || format!("ai-slash-{slug}")
                        })
                        .w_full()
                        .max_w(item_max_w)
                        .px(px(8.))
                        .py(px(6.))
                        .rounded(px(netcatty_ui::tokens::RADIUS_MD))
                        .cursor_pointer()
                        .when(i == active, |s| s.bg(t.list_item_active_bg()))
                        .when(i != active, |s| s.hover(move |s| s.bg(t.list_item_hover_bg())))
                        .on_hover(move |inside, _, cx| {
                            if *inside {
                                let mut p = rt_hover.lock();
                                if p.slash.active != i {
                                    p.slash.active = i;
                                    cx.refresh_windows();
                                }
                            }
                        })
                        .on_click(move |_, w, cx| choose(i, &rt_click, &key, &submit, w, cx))
                        .child(
                            div()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .text_size(px(12.))
                                .child(
                                    Icon::new(if system {
                                        IconName::Command
                                    } else if is_skill {
                                        IconName::Package
                                    } else {
                                        IconName::MessageSquare
                                    })
                                    .size(px(12.))
                                    .flex_shrink_0()
                                    .text_color(if system {
                                        t.primary.alpha(0.6)
                                    } else {
                                        t.muted_foreground.alpha(0.55)
                                    }),
                                )
                                .when(!system && !is_skill, |d| {
                                    d.child(
                                        div()
                                            .truncate()
                                            .min_w_0()
                                            .text_color(t.foreground.alpha(0.90))
                                            .child(item.name().to_owned()),
                                    )
                                })
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .when(!system && !is_skill, |d| {
                                            d.font_family(netcatty_ui::tokens::MONO_FONT_FAMILY)
                                        })
                                        .text_color(if system || is_skill {
                                            t.foreground.alpha(0.9)
                                        } else {
                                            t.muted_foreground.alpha(0.45)
                                        })
                                        .child(format!("/{}", item.slug())),
                                ),
                        )
                        .when(!desc.is_empty(), |d| {
                            d.child(
                                div()
                                    .pl(px(20.))
                                    .text_size(px(10.))
                                    .line_height(px(18.))
                                    .when(!system, |d| d.max_h(px(36.)).overflow_hidden())
                                    .text_color(t.muted_foreground.alpha(0.62))
                                    .child(desc),
                            )
                        })
                        .into_any_element()
                }
            })
            .with_sizing_behavior(ListSizingBehavior::Infer)
            .max_h(px(272.))
            .w_full(),
        );
    } else {
        list = list.child(
            div()
                .id("empty")
                .debug_selector(|| "ai-slash-empty".into())
                .px(px(12.))
                .py(px(16.))
                .text_center()
                .text_size(px(12.))
                .text_color(t.muted_foreground.alpha(0.7))
                .child(labels.text(if empty {
                    "ai.chat.slashEmptyHint"
                } else {
                    "ai.chat.slashNoResults"
                })),
        );
    }
    let overlay = div()
        .id("slash-menu")
        .max_w(room)
        .bg(t.popover)
        .text_color(t.popover_foreground)
        .border_1()
        .border_color(t.border.alpha(0.5))
        .rounded(px(8.))
        .shadow_lg()
        .occlude()
        .child(list);
    deferred(
        anchored()
            .anchor(Anchor::BottomLeft)
            .position(point(bounds.left(), bounds.top() - px(8.)))
            .snap_to_window_with_margin(px(8.))
            .child(overlay),
    )
    .with_priority(netcatty_ui::overlay::Z_POPOVER)
    .into_any_element()
}
