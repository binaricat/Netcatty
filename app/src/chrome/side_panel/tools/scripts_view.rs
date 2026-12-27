use super::*;

use super::super::state::ScriptSnippet;
use std::collections::HashMap;

mod running;

#[derive(Clone, PartialEq, Eq)]
enum LibraryTreeRow {
    Snippet {
        idx: usize,
        snippet: ScriptSnippet,
        indent_level: usize,
        show_pkg_sub: bool,
        is_selected: bool,
    },
    Package {
        row_seq: usize,
        pkg: String,
        depth: usize,
        expanded: bool,
        has_children: bool,
        count_label: String,
    },
}

struct LibraryListState {
    layout: ListState,
    keys: Vec<(bool, String, bool)>,
    query: String,
}

impl LibraryListState {
    fn new() -> Self {
        Self {
            layout: ListState::new(0, ListAlignment::Top, px(240.0)),
            keys: Vec::new(),
            query: String::new(),
        }
    }

    fn update(&mut self, next: Vec<(bool, String, bool)>, query: &str) {
        if self.query != query {
            self.layout.reset(next.len());
            self.keys = next;
            self.query.clear();
            self.query.push_str(query);
            return;
        }
        let prefix = self
            .keys
            .iter()
            .zip(&next)
            .take_while(|(a, b)| a == b)
            .count();
        let suffix = self.keys[prefix..]
            .iter()
            .rev()
            .zip(next[prefix..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        if prefix + suffix != self.keys.len() || prefix + suffix != next.len() {
            let new_len = next.len();
            self.layout
                .splice(prefix..self.keys.len() - suffix, new_len - prefix - suffix);
            self.keys = next;
        }
    }
}

fn render_library_row(
    ix: usize,
    row: &LibraryTreeRow,
    multi: bool,
    tokens: &NetcattyTokens,
    dispatch: SidePanelDispatcher,
) -> AnyElement {
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let hover_bg = tokens.host_tree_row_hover;
    let inner: AnyElement = match row {
        LibraryTreeRow::Snippet {
            idx,
            snippet: snip,
            indent_level,
            show_pkg_sub,
            is_selected,
        } => {
            let tooltip_name = snip.name.clone();
            let tooltip_command = crate::chrome::vault::snippets::preview::tooltip(&snip.command);
            let snip_id = snip.id.clone();
            let on_click_row = dispatch.clone();
            let on_menu = dispatch;
            let menu_id = snip.id.clone();
            let selector = format!("script-row-{}", snip.id);
            let indent_px = 8.0 + *indent_level as f32 * 14.0;
            let is_selected = *is_selected;
            let show_pkg_sub = *show_pkg_sub;
            div()
                .id(("sp-script-row", *idx))
                .debug_selector(move || selector)
                .on_mouse_down(MouseButton::Right, move |ev, window, cx| {
                    cx.stop_propagation();
                    on_menu(
                        SidePanelAction::ScriptsRowMenu(menu_id.clone(), ev.position),
                        window,
                        cx,
                    )
                })
                .w_full()
                .h(px(28.0))
                .pl(px(indent_px))
                .pr(px(12.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .cursor_pointer()
                .when(is_selected, |el| el.bg(tokens.primary.alpha(0.12)))
                .hover(move |s| s.bg(hover_bg))
                .on_click(move |_, window, cx| {
                    if multi {
                        on_click_row(
                            SidePanelAction::ScriptsToggleSelectSnippet(snip_id.clone()),
                            window,
                            cx,
                        );
                    } else {
                        on_click_row(
                            SidePanelAction::ScriptsRunSnippet(snip_id.clone()),
                            window,
                            cx,
                        );
                    }
                })
                .tooltip(move |w, cx| {
                    let label = tooltip_name.clone();
                    let command = tooltip_command.clone();
                    gpui_kit::component::tooltip::Tooltip::element(move |_, _| {
                        div()
                            .max_w(px(384.))
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(div().font_weight(FontWeight::MEDIUM).child(label.clone()))
                            .child(
                                div()
                                    .font_family(MONO_FONT_FAMILY)
                                    .text_size(px(11.))
                                    .max_h(px(144.))
                                    .line_height(px(15.))
                                    .overflow_hidden()
                                    .debug_selector(|| "script-library-command-tooltip".into())
                                    .child(if command.is_empty() { "—".to_owned() } else { command.clone() }),
                            )
                    })
                    .build(w, cx)
                })
                .child(div().w(px(12.)).flex_shrink_0())
                .child(if multi {
                    Icon::new(if is_selected {
                        IconName::SquareCheck
                    } else {
                        IconName::Square
                    })
                    .size(px(13.0))
                    .text_color(if is_selected { tokens.primary } else { muted })
                } else {
                    Icon::new(if snip.is_script {
                        IconName::Play
                    } else {
                        IconName::Zap
                    })
                    .size(px(12.5))
                    .text_color(if snip.is_script { tokens.primary } else { muted })
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(fg)
                        .truncate()
                        .child(snip.name.clone()),
                )
                .when(show_pkg_sub && !snip.package_path.is_empty(), |r| {
                    r.child(
                        div()
                            .max_w(relative(0.4))
                            .flex_shrink_0()
                            .text_size(px(10.))
                            .text_color(muted)
                            .truncate()
                            .child(snip.package_path.clone()),
                    )
                })
                .into_any_element()
        }
        LibraryTreeRow::Package {
            row_seq,
            pkg,
            depth,
            expanded,
            has_children,
            count_label,
        } => {
            let name = pkg.rsplit('/').next().unwrap_or(pkg).to_owned();
            let pkg_toggle = pkg.clone();
            div()
                .id(("sp-script-pkg", *row_seq))
                .w_full()
                .h(px(30.0))
                .pl(px(8.0 + *depth as f32 * 14.0))
                .pr(px(12.0))
                .rounded(px(6.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .on_click(move |_, window, cx| {
                    dispatch(
                        SidePanelAction::ScriptsTogglePackage(pkg_toggle.clone()),
                        window,
                        cx,
                    );
                })
                .child(div().when(!*has_children, |el| el.opacity(0.0)).child(
                    Icon::new(if *expanded {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    })
                    .size(px(12.0))
                    .text_color(muted),
                ))
                .child(
                    Icon::new(IconName::Package)
                        .size(px(13.0))
                        .text_color(tokens.primary),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(fg)
                        .truncate()
                        .child(name),
                )
                .child(
                    div()
                        .text_size(px(10.0))
                        .text_color(muted)
                        .child(count_label.clone()),
                )
                .into_any_element()
        }
    };
    div()
        .w_full()
        .when(ix > 0, |el| el.pt(px(6.0)))
        .child(inner)
        .into_any_element()
}

// Preserve library order and include parents implied by nested snippets.
#[derive(Default)]
pub(super) struct PackageIndex<'a> {
    pub(super) children: HashMap<&'a str, Vec<&'a str>>,
    pub(super) direct: HashMap<&'a str, Vec<&'a ScriptSnippet>>,
    totals: HashMap<&'a str, usize>,
}

impl<'a> PackageIndex<'a> {
    pub(super) fn new(state: &'a ScriptsPanelState, packages: &'a [String]) -> Self {
        let mut index = Self::default();
        for path in packages {
            let parent = path.rsplit_once('/').map_or("", |(parent, _)| parent);
            index.children.entry(parent).or_default().push(path);
        }
        for script in &state.snippets {
            let mut path = script.package_path.as_str();
            if path.trim().is_empty() {
                continue;
            }
            index.direct.entry(path).or_default().push(script);
            loop {
                *index.totals.entry(path).or_default() += 1;
                let Some((parent, _)) = path.rsplit_once('/') else { break };
                path = parent;
            }
        }
        index
    }

    pub(super) fn count_label(&self, pkg: &str, messages: Messages) -> String {
        let count = self.totals.get(pkg).copied().unwrap_or_default();
        messages.format("snippets.package.count", &[("count", &count.to_string())])
    }
}

pub fn render_scripts_panel(
    tokens: &NetcattyTokens,
    state: &ScriptsPanelState,
    dispatch: SidePanelDispatcher,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
        let input_owner = window.window_handle().window_id();
    let ui = to_ui_tokens(tokens);
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let hover_bg = tokens.host_tree_row_hover;
    let rose: Hsla = rgb(ROSE_500).into();

    let messages = crate::chrome::i18n::Messages::current(cx);
    let library_label = messages.text("scripts.sidePanel.library");
    let running_label = messages.text("scripts.sidePanel.running");
    let focus_ring = tokens.ring;
    let search_input = UiInputRegistry::ensure(
        SCRIPTS_SEARCH_KEY,
        &state.search_query,
        messages.text("snippets.searchPlaceholder"),
        window,
        cx,
    );
    let live_query = if state.search_expanded {
        UiInputRegistry::value(input_owner, SCRIPTS_SEARCH_KEY, cx)
            .trim()
            .to_lowercase()
    } else {
        String::new()
    };

    let on_lib = dispatch.clone();
    let on_run_tab = dispatch.clone();

    // Official `ScriptsSidePanel.tsx` h-8 sub-view tab bar (`Library` | `Running`)
    let sub_tab_bar = div()
        .w_full()
        .h(px(32.0))
        .px(px(8.0))
        .flex_shrink_0()
        .border_b_1()
        .border_color(tokens.border.alpha(0.5))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .child(
            div()
                .id("sp-scripts-tab-lib")
                .role(Role::Button)
                .aria_label(library_label)
                .focusable()
                .tab_index(0)
                .focus_visible(move |style| style.border_1().border_color(focus_ring))
                .flex_1()
                .h(px(24.0))
                .rounded(px(6.0))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .when(state.active_tab == ScriptsTab::Library, |el| {
                    el.bg(tokens.primary).text_color(tokens.primary_foreground)
                })
                .when(state.active_tab != ScriptsTab::Library, |el| {
                    el.text_color(muted)
                        .hover(move |s| s.bg(hover_bg).text_color(fg))
                })
                .on_click(move |_, window, cx| {
                    on_lib(
                        SidePanelAction::ScriptsSetTab(ScriptsTab::Library),
                        window,
                        cx,
                    );
                })
                .child(library_label),
        )
        .child(
            div()
                .id("sp-scripts-tab-running")
                .debug_selector(|| "sp-scripts-tab-running".into())
                .role(Role::Button)
                .aria_label(running_label)
                .focusable()
                .tab_index(0)
                .focus_visible(move |style| style.border_1().border_color(focus_ring))
                .flex_1()
                .h(px(24.0))
                .rounded(px(6.0))
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(5.0))
                .cursor_pointer()
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .when(state.active_tab == ScriptsTab::Running, |el| {
                    el.bg(tokens.primary).text_color(tokens.primary_foreground)
                })
                .when(state.active_tab != ScriptsTab::Running, |el| {
                    el.text_color(muted)
                        .hover(move |s| s.bg(hover_bg).text_color(fg))
                })
                .on_click(move |_, window, cx| {
                    on_run_tab(
                        SidePanelAction::ScriptsSetTab(ScriptsTab::Running),
                        window,
                        cx,
                    );
                })
                .child(running_label),
        );

    // New Package is a panel-level modal in Electron (`absolute inset-0` on the panel
    // root), so its backdrop has to cover the sub-view tab bar. The inline creator for
    // New Snippet / New Script stays inside the Library body.
    // Collapsible inline creator panel for New Snippet / New Script / New Package
    let (package_modal, inline_creator) = render_scripts_creator_panel(tokens, &ui, fg, muted, hover_bg, messages, state, &dispatch, window, cx);
    // Electron focuses the package name input as soon as the dialog opens (a 30 ms timer), so
    // the caret is visible without a click. Focus once per open, deferred by a tick so the
    // field is mounted, and arm it again when the dialog closes.
    let pkg_focus_done = window.use_keyed_state(
        SharedString::from("sp-scripts-pkg-modal-focus"),
        cx,
        |_, _| false,
    );
    if state.new_item_mode == Some(ScriptsNewItemMode::Package) {
        if !*pkg_focus_done.read(cx) {
            pkg_focus_done.update(cx, |done, _| *done = true);
            // same pattern as `new_library_command`: the field only exists from the next frame
            window.on_next_frame(|window, cx| {
                UiInputRegistry::focus(SCRIPTS_NEW_NAME_KEY, window, cx);
            });
        }
    } else if *pkg_focus_done.read(cx) {
        pkg_focus_done.update(cx, |done, _| *done = false);
    }

    let body: AnyElement = match state.active_tab {
        ScriptsTab::Library => {
            // Official `ScriptsSidePanel.tsx` icon toolbar:
            // Search | Expand | Minimize2 | CheckSquare | ml-auto | Plus | FolderPlus | Play
            let icon_toolbar = div()
                .w_full()
                .px(px(8.0))
                .py(px(6.0))
                .flex_shrink_0()
                .border_b_1()
                .border_color(tokens.border.alpha(0.45))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .child(toolbar_icon_btn(
                    "sp-scripts-btn-search",
                    IconName::Search,
                    state.search_expanded || !state.search_query.is_empty(),
                    false,
                    tokens,
                    SidePanelAction::ScriptsToggleSearch,
                    dispatch.clone(),
                ))
                .child(toolbar_icon_btn(
                    "sp-scripts-btn-expand",
                    IconName::Expand,
                    false,
                    state.packages.is_empty(),
                    tokens,
                    SidePanelAction::ScriptsExpandAllPackages,
                    dispatch.clone(),
                ))
                .child(toolbar_icon_btn(
                    "sp-scripts-btn-collapse",
                    IconName::Minimize2,
                    false,
                    state.packages.is_empty(),
                    tokens,
                    SidePanelAction::ScriptsCollapseAllPackages,
                    dispatch.clone(),
                ))
                .child(toolbar_icon_btn(
                    "sp-scripts-btn-select",
                    IconName::SquareCheck,
                    state.multi_select_mode,
                    false,
                    tokens,
                    SidePanelAction::ScriptsToggleMultiSelect,
                    dispatch.clone(),
                ))
                .child(div().flex_1())
                .child(toolbar_icon_btn(
                    "sp-scripts-btn-new-snip",
                    IconName::Plus,
                    state.new_item_mode == Some(ScriptsNewItemMode::Snippet),
                    false,
                    tokens,
                    SidePanelAction::ScriptsOpenNewItem(ScriptsNewItemMode::Snippet),
                    dispatch.clone(),
                ))
                .child(toolbar_icon_btn(
                    "sp-scripts-btn-new-pkg",
                    IconName::FolderPlus,
                    state.new_item_mode == Some(ScriptsNewItemMode::Package),
                    false,
                    tokens,
                    SidePanelAction::ScriptsOpenNewItem(ScriptsNewItemMode::Package),
                    dispatch.clone(),
                ))
                .child(toolbar_icon_btn(
                    "sp-scripts-btn-new-script",
                    IconName::Play,
                    state.new_item_mode == Some(ScriptsNewItemMode::Script),
                    false,
                    tokens,
                    SidePanelAction::ScriptsOpenNewItem(ScriptsNewItemMode::Script),
                    dispatch.clone(),
                ));

            // Multi-select bulk bar
            let multi_bar = (!state.selected_snippet_ids.is_empty()).then(|| {
                let on_del = dispatch.clone();
                let on_clr = dispatch.clone();
                div()
                    .w_full()
                    .px(px(10.0))
                    .py(px(5.0))
                    .flex_shrink_0()
                    .bg(tokens.primary.alpha(0.08))
                    .border_b_1()
                    .border_color(tokens.border.alpha(0.45))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(fg)
                            .child(format!("{} selected", state.selected_snippet_ids.len())),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .id("sp-scripts-bulk-del").debug_selector(||"sp-scripts-bulk-del".into())
                                    .w(px(22.0))
                                    .h(px(22.0))
                                    .rounded(px(4.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .text_color(rose)
                                    .hover(move |s| s.bg(rose.alpha(0.16)))
                                    .on_click(move |_, window, cx| {
                                        on_del(SidePanelAction::ScriptsDeleteSelected, window, cx);
                                    })
                                    .child(Icon::new(IconName::Trash).size(px(12.0))),
                            )
                            .child(
                                div()
                                    .id("sp-scripts-bulk-clear")
                                    .w(px(22.0))
                                    .h(px(22.0))
                                    .rounded(px(4.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .text_color(muted)
                                    .hover(move |s| s.bg(hover_bg).text_color(fg))
                                    .on_click(move |_, window, cx| {
                                        on_clr(SidePanelAction::ScriptsClearSelection, window, cx);
                                    })
                                    .child(Icon::new(IconName::X).size(px(12.0))),
                            ),
                    )
                    .into_any_element()
            });

            let empty_library = state.snippets.is_empty() && state.packages.is_empty();
            let tree_rows: Vec<LibraryTreeRow> = if !live_query.is_empty() {
                // Search mode: flat matching rows with package subtitle
                state
                    .snippets
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| {
                        s.name.to_lowercase().contains(&live_query)
                            || s.command.to_lowercase().contains(&live_query)
                    })
                    .map(|(idx, snip)| LibraryTreeRow::Snippet {
                        idx,
                        is_selected: state.selected_snippet_ids.contains(&snip.id),
                        snippet: snip.clone(),
                        indent_level: 0,
                        show_pkg_sub: true,
                    })
                    .collect()
            } else {
                // Hierarchical package tree (`PackageRow` + indented `SnippetRow`s)
                let mut rows: Vec<LibraryTreeRow> = Vec::new();
                let mut row_seq: usize = 0;

                // Unpackaged root snippets
                for snip in state
                    .snippets
                    .iter()
                    .filter(|s| s.package_path.trim().is_empty())
                {
                    rows.push(LibraryTreeRow::Snippet {
                        idx: row_seq,
                        is_selected: state.selected_snippet_ids.contains(&snip.id),
                        snippet: snip.clone(),
                        indent_level: 0,
                        show_pkg_sub: false,
                    });
                    row_seq += 1;
                }
                let packages = state.all_packages();
                let index = PackageIndex::new(state, &packages);
                let mut paths: Vec<_> = index
                    .children
                    .get("")
                    .into_iter()
                    .flatten()
                    .rev()
                    .map(|&path| (path, 0usize, false))
                    .collect();
                while let Some((pkg, depth, emit_children)) = paths.pop() {
                    if emit_children {
                        for snip in index.direct.get(pkg).into_iter().flatten() {
                            rows.push(LibraryTreeRow::Snippet {
                                idx: row_seq,
                                is_selected: state.selected_snippet_ids.contains(&snip.id),
                                snippet: (*snip).clone(),
                                indent_level: depth + 1,
                                show_pkg_sub: false,
                            });
                            row_seq += 1;
                        }
                        continue;
                    }
                    let expanded = state.expanded_packages.contains(pkg);
                    let has_children =
                        index.direct.contains_key(pkg) || index.children.contains_key(pkg);
                    rows.push(LibraryTreeRow::Package {
                        row_seq,
                        pkg: pkg.to_owned(),
                        depth,
                        expanded,
                        has_children,
                        count_label: index.count_label(pkg, messages),
                    });
                    row_seq += 1;

                    if expanded {
                        paths.push((pkg, depth, true));
                        paths.extend(
                            index
                                .children
                                .get(pkg)
                                .into_iter()
                                .flatten()
                                .rev()
                                .map(|&path| (path, depth + 1, false)),
                        );
                    }
                }

                rows
            };

            let layout_keys: Vec<(bool, String, bool)> = tree_rows
                .iter()
                .enumerate()
                .map(|(ix, row)| match row {
                    LibraryTreeRow::Package { pkg, .. } => (true, pkg.clone(), ix == 0),
                    LibraryTreeRow::Snippet { snippet, .. } => (false, snippet.id.clone(), ix == 0),
                })
                .collect();
            let list_entity = window.use_keyed_state(
                SharedString::from("sp-scripts-library-virtual"),
                cx,
                |_, _| LibraryListState::new(),
            );
            let list_layout = list_entity.update(cx, |s, _| {
                s.update(layout_keys, &live_query);
                s.layout.clone()
            });
            let tree_empty = tree_rows.is_empty();
            let virtual_tree = (!tree_empty).then(|| {
                let rows = std::rc::Rc::new(tree_rows);
                let multi = state.multi_select_mode;
                let palette = *tokens;
                let row_dispatch = dispatch.clone();
                gpui_kit::list(list_layout, move |ix, _, _| {
                    render_library_row(ix, &rows[ix], multi, &palette, row_dispatch.clone())
                })
                .flex_1()
                .min_h_0()
                .w_full()
            });

            // Bottom action bar (`New Script` + `Record` / `Stop Recording`) matching `ScriptsSidePanel.tsx`
            let new_script_label = messages.text("scripts.sidePanel.newScript");
            let record_label = if state.recording {
                messages.text("scripts.recording.active")
            } else {
                messages.text("scripts.recording.start")
            };
            let on_new_script_footer = dispatch.clone();
            let on_record_footer = dispatch.clone();
            let bottom_bar = div()
                .w_full()
                .px(px(8.0))
                .py(px(8.0))
                .flex_shrink_0()
                .border_t_1()
                .border_color(tokens.border.alpha(0.5))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .id("sp-scripts-footer-new")
                        .flex_1()
                        .h(px(32.0))
                        .rounded(px(6.0))
                        .bg(tokens.secondary.alpha(0.6))
                        .text_color(fg)
                        .cursor_pointer()
                        .hover(move |s| s.bg(tokens.secondary))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .text_size(px(12.0))
                        .on_click(move |_, window, cx| {
                            on_new_script_footer(
                                SidePanelAction::ScriptsOpenNewItem(ScriptsNewItemMode::Script),
                                window,
                                cx,
                            );
                        })
                        .child(new_script_label),
                )
                .child(
                    div()
                        .id("sp-scripts-record")
                        .flex_1()
                        .h(px(32.0))
                        .rounded(px(6.0))
                        .cursor_pointer()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .text_size(px(12.0))
                        .when(state.recording, |el| {
                            el.bg(rose.alpha(0.15))
                                .text_color(rose)
                                .hover(move |s| s.bg(rose.alpha(0.25)))
                        })
                        .when(!state.recording, |el| {
                            el.bg(tokens.secondary.alpha(0.6))
                                .text_color(fg)
                                .hover(move |s| s.bg(tokens.secondary))
                        })
                        .on_click(move |_, window, cx| {
                            on_record_footer(SidePanelAction::ScriptsToggleRecord, window, cx);
                        })
                        .child(record_label),
                )
                .child(
                    div()
                        .w(px(32.0))
                        .h(px(32.0))
                        .flex_shrink_0()
                        .rounded(px(6.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(muted)
                        .child(Icon::new(IconName::Info).size(px(15.0))),
                );

            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .relative()
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(icon_toolbar)
                .when(state.search_expanded, |el| {
                    el.child(
                        div()
                            .w_full()
                            .h(px(36.0))
                            .px(px(8.0))
                            .flex_shrink_0()
                            .flex()
                            .flex_row()
                            .items_center()
                            .border_t_1()
                            .border_color(tokens.border.alpha(0.5))
                            .child(
                                div().w_full().h(px(28.0)).rounded(px(6.0)).bg(tokens.muted.alpha(0.3)).px(px(8.0))
                                    .flex().items_center().gap(px(8.0))
                                    .child(Icon::new(IconName::Search).size(px(12.0)).text_color(muted))
                                    .child(div().flex_1().min_w_0().child(Input::new(&search_input).appearance(false).p_0().text_size(px(12.0)).cleanable(true))),
                            ),
                    )
                })
                .when_some(inline_creator, |el, panel| el.child(panel))
                .when_some(multi_bar, |el, bar| el.child(bar))
                .child(
                    div()
                        .id("sp-scripts-library")
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .flex()
                        .flex_col()
                        .when(empty_library, |el| {
                            el.child(
                                div()
                                    .debug_selector(|| "sp-scripts-empty-library".into())
                                    .w_full()
                                    .py(px(32.0))
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .text_color(muted)
                                    .child(
                                        div()
                                            .mb(px(8.0))
                                            .opacity(0.4)
                                            .child(Icon::new(IconName::Zap).size(px(24.0)).text_color(muted)),
                                    )
                                    .child(div().text_size(px(12.0)).child(messages.text("terminal.toolbar.noSnippets"))),
                            )
                        })
                        .when(!empty_library && tree_empty && !live_query.is_empty(), |el| {
                            el.child(
                                div()
                                    .debug_selector(|| "sp-scripts-no-results".into())
                                    .w_full()
                                    .px(px(12.0))
                                    .py(px(16.0))
                                    .text_size(px(12.0))
                                    .italic()
                                    .text_color(muted)
                                    .text_center()
                                    .child(messages.text("common.noResultsFound")),
                            )
                        })
                        .when_some(virtual_tree, |el, list| el.child(list)),
                )
                .child(bottom_bar)
                .into_any_element()
        }
        ScriptsTab::Running => {
            running::render_running_tab(tokens, state, messages, dispatch.clone(), window, cx)
        }
    };

    div()
        .id("sp-scripts-root")
        .flex_1()
        .min_h_0()
        .w_full()
        .relative()
        .flex()
        .flex_col()
        .overflow_hidden()
        .child(sub_tab_bar)
        .when_some(
            render_status_strip(tokens, state.status_notice.as_deref()),
            |el, strip| el.child(strip),
        )
        .child(body)
        .when_some(package_modal, |el, modal| el.child(modal))
        .into_any_element()
}

// ---------------------------------------------------------------------------
// 4. Command History
// ---------------------------------------------------------------------------

