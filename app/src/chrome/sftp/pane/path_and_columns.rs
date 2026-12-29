use super::*;

mod drive_picker;
use netcatty_sftp_core::path::BreadcrumbPath;

pub(super) struct PathKeyBindings;
impl Global for PathKeyBindings {}

pub(super) fn render_breadcrumb_bar<V: 'static>(
    tokens: &NetcattyTokens,
    state: &SftpWorkspaceState,
    side: SftpPaneSide,
    tab: &SftpTabState,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let ui_tokens = to_ui_tokens(tokens);
    let p = side.id_prefix();
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let hover_bg = tokens.secondary.alpha(0.60);

    if let Some(edit) = tab.path_edit {
        let options = state.path_suggestions(tab);
        let selected = tab.path_suggestion.filter(|index| *index < options.len());
        let chosen = selected.map(|index| options[index].0.clone());
        let count = options.len();
        // Input and Root bind arrows and Tab as GPUI actions before raw key events.
        if !cx.has_global::<PathKeyBindings>() {
            let context = Some("SftpPathInput > Input");
            cx.bind_keys([
                // Electron checks event.key even while Shift is held. The handlers
                // propagate to text selection or focus traversal without a candidate.
                KeyBinding::new("down", NextPathSuggestion, context),
                KeyBinding::new("shift-down", NextPathSuggestion, context),
                KeyBinding::new("up", PreviousPathSuggestion, context),
                KeyBinding::new("shift-up", PreviousPathSuggestion, context),
                KeyBinding::new("tab", CompletePathSuggestion, context),
                KeyBinding::new("shift-tab", CompletePathSuggestion, context),
                KeyBinding::new("escape", CancelPathEdit, context),
            ]);
            cx.set_global(PathKeyBindings);
        }
        let next = on_action.clone();
        let previous = on_action.clone();
        let fill = on_action.clone();
        let cancel = on_action.clone();
        let complete = chosen.clone();
        let change = on_action.clone();
        let enter = on_action.clone();
        let blur = on_action.clone();
        let hover = tokens.secondary.alpha(0.6);
        let highlight = tokens.secondary.alpha(0.8);
        let input = SftpBoundInput::new(
            format!("sftp.path.{p}.{}",tab.id), &tab.path_input, "/path/to/directory", &ui_tokens, cx,
            move |view, value, window, cx| change(view, SftpAction::SetPathInput { side, edit, value, completion: None }, window, cx),
        )
        .size(NcInputSize::Xs)
        .height(px(20.))
        .auto_focus(true)
        .select_on_open(edit)
        .on_enter(cx, move |view, value, window, cx| {
            enter(view, SftpAction::CommitPathEdit { side, edit, value: chosen.clone().unwrap_or(value) }, window, cx);
        })
        .on_blur(cx, move |view, value, window, cx| {
            blur(view, SftpAction::CommitPathEdit { side, edit, value }, window, cx);
        });
        return div().id(SharedString::from(format!("sftp-path-edit-{p}"))).relative().flex_1()
            .debug_selector(move || format!("sftp-path-edit-{p}"))
            .min_w_0().child(input)
            .key_context("SftpPathInput")
            .when(side == SftpPaneSide::Sidebar, |path| file_filter_scope(path, side, state, on_action.clone(), cx))
            .on_action(cx.listener(move |view, _: &NextPathSuggestion, window, cx| {
                if count == 0 { cx.propagate(); return; }
                let index = selected.map_or(0, |idx| (idx + 1) % count);
                next(view, SftpAction::HighlightPathSuggestion { side, edit, index }, window, cx);
            }))
            .on_action(cx.listener(move |view, _: &PreviousPathSuggestion, window, cx| {
                if count == 0 { cx.propagate(); return; }
                let index = selected.map_or(count - 1, |idx| (idx + count - 1) % count);
                previous(view, SftpAction::HighlightPathSuggestion { side, edit, index }, window, cx);
            }))
            .on_action(cx.listener(move |view, _: &CompletePathSuggestion, window, cx| {
                let Some(value) = complete.as_ref() else { cx.propagate(); return; };
                fill(view, SftpAction::SetPathInput { side, edit, value: value.clone(), completion: selected }, window, cx);
            }))
            .on_action(cx.listener(move |view, _: &CancelPathEdit, window, cx| {
                cancel(view, SftpAction::CancelPathEdit(side), window, cx);
            }))
            .when(count > 0, |bar| bar.child(deferred(
                div().id(SharedString::from(format!("sftp-path-suggestions-{p}")))
                    .debug_selector(move || format!("sftp-path-suggestions-{p}"))
                    .absolute().left_0().right_0().top(px(24.)).max_h(px(192.)).overflow_y_scroll()
                    .bg(tokens.popover).border_1().border_color(tokens.border).rounded(px(RADIUS_MD))
                    .shadow_lg().flex().flex_col()
                    .children(options.into_iter().enumerate().map(|(index,(path,folder))| {
                        let submit = on_action.clone();
                        let value = path.clone();
                        div().id(SharedString::from(format!("sftp-path-choice-{p}-{index}")))
                            .debug_selector(move || format!("sftp-path-choice-{p}-{index}"))
                            .role(Role::Button).aria_label(path.clone()).aria_selected(selected == Some(index)).flex().items_center()
                            .gap(px(8.)).px(px(12.)).py(px(8.)).flex_shrink_0().cursor_pointer()
                            .text_size(px(12.)).font_family(MONO_FONT_FAMILY)
                            .when(selected == Some(index), |row| row.bg(highlight))
                            .hover(move |row| row.bg(hover))
                            .on_mouse_down(MouseButton::Left, cx.listener(move |view, _, window, cx| {
                                cx.stop_propagation();
                                window.prevent_default();
                                submit(view, SftpAction::CommitPathEdit { side, edit, value: value.clone() }, window, cx);
                            }))
                            .child(Icon::new(if folder { IconName::Folder } else { IconName::House })
                                .size(px(12.)).text_color(if folder { tokens.primary } else { muted }))
                            .child(div().flex_1().min_w_0().truncate().child(path))
                    }))
            ).with_priority(netcatty_ui::overlay::Z_POPOVER)))
            .into_any_element();
    }

    let messages = netcatty_ui::i18n::Messages::current(cx);
    let tooltip = move |text: SharedString| netcatty_ui::controls::nc_tooltip_builder(text, ui_tokens);
    let bar_hover = tokens.secondary.alpha(0.5);
    let display_path = tab.toolbar_display_path();
    let breadcrumb = BreadcrumbPath::new(display_path, &tab.home_path);
    let root = breadcrumb.root.clone();
    let at_root = breadcrumb.at_root;
    let parts: Vec<_> = breadcrumb.segments().collect();
    let split = split_breadcrumb_parts(&parts, SFTP_BREADCRUMB_MAX_VISIBLE_PARTS);
    let hidden = split.hidden.iter()
        .map(|(label, _)| *label).collect::<Vec<_>>().join(" > ");
    let on_edit_dbl = on_action.clone();
    let on_home = on_action.clone();
    let on_root = on_action.clone();
    let chevron = |muted: Hsla| {
        Icon::new(IconName::ChevronRight).size(px(12.0)).text_color(muted.alpha(0.40))
    };

    let trailing_len = split.trailing.len();
    let leading_chevron = !split.hidden.is_empty() || trailing_len > 0;
    let leading_el = split.leading.map(|(idx, label, path)| {
        if tab.is_local && root.ends_with(":\\") {
            return drive_picker::render(tokens, side, &tab.id, label, leading_chevron, on_action.clone(), cx);
        }
        breadcrumb_segment(&SegmentCtx { p, side, tokens, is_last: idx + 1 == parts.len(), chevron: leading_chevron, idx, label, path }, &on_action, cx)
    });
    let trailing_els: Vec<AnyElement> = split
        .trailing
        .into_iter()
        .enumerate()
        .map(|(n, (idx, label, path))| {
            breadcrumb_segment(
                &SegmentCtx { p, side, tokens, is_last: idx + 1 == parts.len(), chevron: n + 1 < trailing_len, idx, label, path },
                &on_action,
                cx,
            )
        })
        .collect();

    div()
        .id(SharedString::from(format!("sftp-breadcrumb-{p}")))
        .debug_selector(move || format!("sftp-breadcrumb-{p}"))
        .cursor_text()
        .aria_label(display_path.to_owned())
        .tooltip(tooltip(format!("{display_path}\n{}", messages.text("sftp.path.doubleClickToEdit")).into()))
        .when(side == SftpPaneSide::Sidebar, |path| file_filter_scope(path, side, state, on_action.clone(), cx))
        .flex_1()
        .min_w_0()
        .h(px(20.0))
        .px(px(4.0))
        .rounded(px(RADIUS_SM))
        .hover(move |bar| bar.bg(bar_hover))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .text_size(px(12.0))
        .text_color(muted)
        .overflow_hidden()
        .on_click(cx.listener(move |view, ev: &ClickEvent, window, cx| {
            if ev.click_count() >= 2 {
                cx.stop_propagation();
                on_edit_dbl(view, SftpAction::BeginEditPath(side), window, cx);
            }
        }))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .flex_shrink_0()
                .child(
                    div()
                        .id(SharedString::from(format!("sftp-bc-home-{p}")))
                        .debug_selector(move || format!("sftp-bc-home-{p}"))
                        .role(Role::Button)
                        .aria_label(messages.text("sftp.goHome"))
                        .tooltip(tooltip(messages.text("sftp.goHome").into()))
                        .p(px(4.0))
                        .rounded(px(RADIUS_SM))
                        .flex_shrink_0()
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover_bg).text_color(fg))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            cx.stop_propagation();
                            on_home(view, SftpAction::NavigateHome(side), window, cx);
                        }))
                        .child(Icon::new(IconName::House).size(px(12.0)))
                        .map(|button| path_button(button, false, tokens)),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("sftp-bc-root-{p}")))
                        .debug_selector(move || format!("sftp-bc-root-{p}"))
                        .role(Role::Button)
                        .aria_label(messages.text("sftp.goRoot"))
                        .tooltip(tooltip(messages.text("sftp.goRoot").into()))
                        .p(px(4.0))
                        .line_height(px(10.0))
                        .rounded(px(RADIUS_SM))
                        .flex_shrink_0()
                        .text_size(px(10.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .when(at_root, |el| el.opacity(0.40).cursor_default())
                        .when(!at_root, |el| {
                            el.cursor_pointer()
                                .hover(move |s| s.bg(hover_bg).text_color(fg))
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    cx.stop_propagation();
                                    on_root(view, SftpAction::NavigateTo { side, path: root.clone() }, window, cx);
                                }))
                        })
                        .child("/")
                        .map(|button| path_button(button, at_root, tokens)),
                )
                .child(chevron(muted))
                .children(leading_el)
                .when(!split.hidden.is_empty(), |el| {
                    el.child(
                        div()
                            .id(SharedString::from(format!("sftp-bc-more-{p}")))
                            .debug_selector(move || format!("sftp-bc-more-{p}"))
                            .tooltip(tooltip(format!("{}: {hidden}", messages.text("sftp.showHiddenPaths")).into()))
                            .px(px(4.0))
                            .py(px(2.0))
                            .flex()
                            .items_center()
                            .flex_shrink_0()
                            .text_color(muted)
                            .child(Icon::new(IconName::Ellipsis).size(px(14.0))),
                    )
                    .when(trailing_len > 0, |el| el.child(chevron(muted)))
                }),
        )
        .when(!trailing_els.is_empty(), |el| {
            // Electron pins the prefix and scrolls a continuous track to its
            // end. Only the segment budget adds an ellipsis. A narrow viewport
            // may clip part of an ancestor, never the end of the current path.
            let mut track = div()
                .flex()
                .items_center()
                .gap(px(4.))
                .children(trailing_els)
                .into_any_element();
            el.child(
                div()
                    .debug_selector(move || format!("sftp-bc-tail-{p}"))
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .h_full()
                    .child(canvas(move |bounds, window, cx| {
                        let extent = track.layout_as_root(
                            size(AvailableSpace::MaxContent, AvailableSpace::MaxContent), window, cx,
                        );
                        let offset = (extent.width - bounds.size.width).max(px(0.));
                        track.prepaint_at(
                            point(bounds.left() - offset, bounds.center().y - extent.height * 0.5),
                            window, cx,
                        );
                        track
                    }, |_, mut track, window, cx| track.paint(window, cx)).size_full()),
            )
        })
        .into_any_element()
}

const SFTP_BREADCRUMB_MAX_VISIBLE_PARTS: f64 = 4.0;

struct BreadcrumbSplit<'a> {
    leading: Option<(usize, String, String)>,
    hidden: &'a [(&'a str, &'a str)],
    trailing: Vec<(usize, String, String)>,
}

/// Match the Electron segment budget, retaining the first segment at any width.
/// Only clickable chips need to own paths for their event handlers.
fn split_breadcrumb_parts<'a>(parts: &'a [(&'a str, &'a str)], budget: f64) -> BreadcrumbSplit<'a> {
    let budget = if budget.is_finite() { budget.floor().max(1.) as usize } else { 1 };
    let first = parts.len().min(1);
    let tail = first + parts.len().saturating_sub(budget);
    BreadcrumbSplit {
        leading: parts.first().map(|&(name, path)| (0, name.to_owned(), path.to_owned())),
        hidden: &parts[first..tail],
        trailing: parts[tail..].iter().enumerate()
            .map(|(offset, &(name, path))| (tail + offset, name.to_owned(), path.to_owned()))
            .collect(),
    }
}

pub(super) struct SegmentCtx<'a> {
    pub(super) p: &'a str,
    pub(super) side: SftpPaneSide,
    pub(super) tokens: &'a NetcattyTokens,
    pub(super) is_last: bool,
    pub(super) chevron: bool,
    pub(super) idx: usize,
    pub(super) label: String,
    pub(super) path: String,
}

/// One Electron breadcrumb chip: `px-1 py-0.5 rounded truncate max-w-[160px]`, the last part
/// `text-foreground font-medium`, followed by a 12px chevron when another part comes after it.
pub(super) fn breadcrumb_segment<V: 'static>(
    ctx: &SegmentCtx<'_>,
    on_action: &(impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static),
    cx: &mut Context<V>,
) -> AnyElement {
    let fg = ctx.tokens.foreground;
    let muted = ctx.tokens.muted_foreground;
    let hover_bg = ctx.tokens.secondary.alpha(0.60);
    let side = ctx.side;
    let path = ctx.path.clone();
    let on_nav = on_action.clone();
    let (prefix, index) = (side.id_prefix(), ctx.idx);
    let chip = div()
        .id(SharedString::from(format!("sftp-bc-{}-{}", ctx.p, ctx.idx)))
        .debug_selector(move || format!("sftp-bc-{prefix}-{index}"))
        .role(Role::Button)
        .aria_label(ctx.label.clone())
        .tooltip(netcatty_ui::controls::nc_tooltip_builder(ctx.label.clone(), to_ui_tokens(ctx.tokens)))
        .line_height(px(16.0))
        .px(px(4.0))
        .py(px(2.0))
        .rounded(px(RADIUS_SM))
        .max_w(px(160.0))
        .flex_shrink_0()
        .truncate()
        .cursor_pointer()
        .when(ctx.is_last, |el| el.font_weight(FontWeight::MEDIUM).text_color(fg))
        .when(!ctx.is_last, |el| el.text_color(muted))
        .hover(move |s| s.bg(hover_bg).text_color(fg))
        .on_click(cx.listener(move |view, ev: &ClickEvent, window, cx| {
            cx.stop_propagation();
            if ev.click_count() >= 2 {
                on_nav(view, SftpAction::BeginEditPath(side), window, cx);
            } else {
                on_nav(view, SftpAction::NavigateTo { side, path: path.clone() }, window, cx);
            }
        }))
        .child(ctx.label.clone())
        .map(|button| path_button(button, false, ctx.tokens));
    let row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .flex_shrink_0()
        .child(chip);
    if ctx.chevron {
        row.child(
            Icon::new(IconName::ChevronRight)
                .size(px(12.0))
                .text_color(muted.alpha(0.40)),
        )
        .into_any_element()
    } else {
        row.into_any_element()
    }
}

gpui_kit::actions!(sftp_filter, [EscapeFileFilter]);
pub(super) struct FilterKeyBindings;
impl Global for FilterKeyBindings {}

/// Inline filename filter shown beneath the toolbar.
pub(super) fn render_filter_bar<V: 'static>(
    tokens: &NetcattyTokens,
    side: SftpPaneSide,
    tab: &SftpTabState,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let ui_tokens = to_ui_tokens(tokens);
    let p = side.id_prefix();
    let messages = netcatty_ui::i18n::Messages::current(cx);
    let on_input = on_action.clone();
    let on_clear = on_action.clone();
    let weak_close = cx.weak_entity();
    let directory = crate::chrome::sftp::state::FilterDirectory::of(tab);
    let target = directory.clone();
    let on_escape = on_action.clone();
    if !cx.has_global::<FilterKeyBindings>() {
        cx.bind_keys([KeyBinding::new(
            "escape",
            EscapeFileFilter,
            Some("SftpFilterInput > Input"),
        )]);
        cx.set_global(FilterKeyBindings);
    }

    div()
        .id(SharedString::from(format!("sftp-filter-bar-{p}")))
        .role(Role::Group)
        .aria_label(messages.text("sftp.filter"))
        .key_context("SftpFilterInput")
        .on_action(cx.listener(move |view, _: &EscapeFileFilter, window, cx| {
            let owner = window.window_handle().window_id();
            if crate::ui_bridge::UiInputRegistry::input(owner, &format!("sftp.filter.{p}"), cx)
                .is_some_and(|input| input.read(cx).is_composing())
            {
                return;
            }
            on_escape(view, SftpAction::EscapeFilter(side), window, cx);
        }))
        .w_full()
        .h(px(32.0))
        .flex_shrink_0()
        .px(px(12.0))
        .gap(px(8.0))
        .bg(tokens.secondary.alpha(0.10))
        .border_b_1()
        .border_color(tokens.border.alpha(0.40))
        .flex()
        .flex_row()
        .items_center()
        .child(
            div().flex_1().min_w_0().child(
                SftpBoundInput::new(
                    format!("sftp.filter.{p}"),
                    &tab.filter_query,
                    messages.text("sftp.filter.placeholder"),
                    &ui_tokens,
                    cx,
                    move |view, query, window, cx| {
                        on_input(view, SftpAction::SetFilter { side, directory: directory.clone(), query }, window, cx);
                    },
                )
                .size(NcInputSize::Inline)
                .leading_icon(IconName::Search)
                .cleanable(true)
                .filter_directory(target)
                .focus_request(tab.filter_focus.and_then(|opening| opening.focus_request())),
            ),
        )
        .child(
            div()
                .id(SharedString::from(format!("sftp-filter-close-tip-{p}")))
                .flex_shrink_0()
                .tooltip(netcatty_ui::controls::nc_tooltip_builder(messages.text("common.close"), ui_tokens))
                .child(
                    NcButton::new(SharedString::from(format!("sftp-filter-close-{p}")), &ui_tokens)
                        .variant(NcButtonVariant::Ghost)
                        .size(NcButtonSize::IconXs)
                        .height(px(24.0))
                        .icon(IconName::X)
                        .icon_size(px(14.0))
                        .accessibility_label(messages.text("common.close"))
                        .on_click(move |_, window, cx| {
                            let _ = weak_close.update(cx, |view, cx| {
                                on_clear(view, SftpAction::DismissFilter(side), window, cx);
                            });
                        }),
                ),
        )
}

pub(super) fn column_padding(_side: SftpPaneSide, _size_visible: bool, density: SftpListDensity) -> Pixels {
    if density == SftpListDensity::Compact {
        px(12.0)
    } else {
        px(16.0)
    }
}

/// Multi-column sortable header (Name / Modified / Size / Kind / Owner).
pub(super) fn render_column_header<V: 'static>(
    tokens: &NetcattyTokens,
    state: &SftpWorkspaceState,
    side: SftpPaneSide,
    tab: &SftpTabState,
    sort_strip: bool,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let p = side.id_prefix();
    let sidebar = side == SftpPaneSide::Sidebar;
    let vis = if sidebar { SftpColumnVisibility::default() } else { state.column_visibility };
    let pane = state.pane(side);
    let on_menu = on_action.clone();
    let on_menu_key = on_action.clone();

    // The first cell starts at the header's 16px inset, even after resizing.
    let anchor = std::rc::Rc::new(std::cell::Cell::new(Point::<Pixels>::default()));
    let measured = anchor.clone();
    let header = div()
        .when(!sidebar, |header| header.on_children_prepainted(move |bounds, _, _| {
            if let Some(name) = bounds.first() {
                measured.set(point(name.origin.x, name.center().y));
            }
        }))
        .id(SharedString::from(format!("sftp-col-header-{p}")))
        .debug_selector(move || format!("sftp-col-header-{p}"))
        .w_full()
        .flex_shrink_0()
        .px(if sidebar { column_padding(side, vis.size, tab.density) } else { px(16.) })
        .bg(tokens.secondary.alpha(0.10))
        .border_b_1()
        .border_color(tokens.border.alpha(0.40))
        .flex()
        .flex_row()
        .items_center()
        .when(sort_strip, |el| el.flex_wrap().justify_between());
    let header = if sidebar {
        header
    } else {
        header.focusable()
        .tab_index(0)
        .aria_label(netcatty_ui::i18n::Messages::current(cx).text("sftp.columns.configure"))
        .on_mouse_down(MouseButton::Right, cx.listener(move |view, event: &MouseDownEvent, window, cx| {
            cx.stop_propagation();
            on_menu(view, SftpAction::OpenColumnMenu(side,event.position), window, cx);
        }))
        .on_key_down(cx.listener(move |view, event: &KeyDownEvent, window, cx| {
            if super::super::column_layout::is_sftp_column_menu_key(
                &event.keystroke.key,
                event.keystroke.modifiers.shift,
            ) {
                cx.stop_propagation();
                window.prevent_default();
                on_menu_key(view, SftpAction::OpenColumnMenu(side, anchor.get()), window, cx);
            }
        }))
    };
    header.when(!sort_strip, |el| el.h(px(SFTP_COLUMN_HEADER_HEIGHT)))
        .child(render_sort_header_cell(
            format!("sftp-col-name-{p}"),
            SftpSortField::Name,
            SftpColumnKey::Name,
            false,
            tokens,
            sort_strip,
            pane,
            tab,
            on_action.clone(),
            cx,
        ))
        .when(vis.modified, |el| {
            el.child(render_sort_header_cell(
                format!("sftp-col-mod-{p}"),
                SftpSortField::Modified,
                SftpColumnKey::Modified,
                false,
                tokens,
                sort_strip,
                pane,
                tab,
                on_action.clone(),
                cx,
            ))
        })
        .when(vis.size, |el| {
            el.child(render_sort_header_cell(
                format!("sftp-col-size-{p}"),
                SftpSortField::Size,
                SftpColumnKey::Size,
                true,
                tokens,
                sort_strip,
                pane,
                tab,
                on_action.clone(),
                cx,
            ))
        })
        .when(vis.file_type, |el| {
            el.child(render_sort_header_cell(
                format!("sftp-col-kind-{p}"),
                SftpSortField::Kind,
                SftpColumnKey::Type,
                true,
                tokens,
                sort_strip,
                pane,
                tab,
                on_action.clone(),
                cx,
            ))
        })
        .when(vis.owner, |el| {
            el.child(render_sort_header_cell(
                format!("sftp-col-owner-{p}"),
                SftpSortField::Owner,
                SftpColumnKey::Owner,
                true,
                tokens,
                sort_strip,
                pane,
                tab,
                on_action,
                cx,
            ))
        })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_sort_header_cell<V: 'static>(
    id: String,
    field: SftpSortField,
    column: SftpColumnKey,
    align_right: bool,
    tokens: &NetcattyTokens,
    sort_strip: bool,
    pane: &SftpPaneState,
    tab: &SftpTabState,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let side = pane.side;
    let active = tab.sort_field == field;
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let arrow = || div().flex_shrink_0().text_color(tokens.primary).child(match tab.sort_order {
        SftpSortOrder::Asc => "↑",
        SftpSortOrder::Desc => "↓",
    });

    let resize = on_action.clone();
    let cell = div()
        .relative()
        .id(SharedString::from(id.clone()))
        .debug_selector(move || id.clone())
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .min_w_0()
        .overflow_hidden()
        .cursor_pointer()
        .text_size(px(11.0))
        .text_color(muted)
        .hover(move |s| s.text_color(fg))
        .when(align_right, |el| el.justify_end())
        .on_click(cx.listener(move |view, _, window, cx| {
            cx.stop_propagation();
            on_action(view, SftpAction::SortBy { side, field }, window, cx);
        }));

    let cell = if sort_strip {
        cell.h(px(28.)).flex_shrink_0().justify_center().px(px(4.))
    } else {
        column_track(cell.h_full(), side, tab.column_widths, column)
    };

    let key = match column {
        SftpColumnKey::Name => "sftp.columns.name",
        SftpColumnKey::Modified => "sftp.columns.modified",
        SftpColumnKey::Size => "sftp.columns.size",
        SftpColumnKey::Type => "sftp.columns.kind",
        SftpColumnKey::Owner => "sftp.columns.owner",
    };
    let label = netcatty_ui::i18n::Messages::current(cx).text(key);
    if sort_strip {
        // Reserve the arrow so toggling a sort never moves the next target.
        return cell.child(label).child(arrow().when(!active, |el| el.invisible()));
    }
    // Reserve the resize gutter inside the track. Padding the flex item itself
    // inflates its zero basis and prevents Modified from shrinking to zero.
    let trailing_arrow = active && !align_right;
    let caption = div()
        .min_w_0()
        .truncate()
        .when(column != SftpColumnKey::Owner && !trailing_arrow, |el| el.mr(px(8.)))
        .child(label.to_uppercase());
    cell.when(active && align_right, |el| el.child(arrow()))
        .child(caption)
        .when(trailing_arrow, |el| el.child(arrow().mr(px(8.))))
        .when(column != SftpColumnKey::Owner && side != SftpPaneSide::Sidebar, |cell| {
            cell.child(resize_handle(pane, tab, column, tokens.primary, resize, cx))
        })
}

#[derive(Clone)]
struct ColumnDrag {
    tab_id: String,
    side: SftpPaneSide,
    column: SftpColumnKey,
    widths: ColumnWidths,
    origin: std::rc::Rc<std::cell::Cell<Pixels>>,
}

fn resize_handle<V: 'static>(
    pane: &SftpPaneState,
    tab: &SftpTabState,
    column: SftpColumnKey,
    color: Hsla,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let side = pane.side;
    let widths = tab.column_widths;
    let tab_id = tab.id.clone();
    let origin = pane.column_press.clone();
    let drag = ColumnDrag { tab_id: tab_id.clone(), side, column, widths, origin: origin.clone() };
    // GPUI starts a drag after delivering the threshold-crossing move.
    // A quick resize may be released before any subsequent DragMoveEvent.
    let start = on_action.clone();
    let first_move = cx.listener(move |view, drag: &ColumnDrag, window, cx| {
        let offset = (window.mouse_position().x - drag.origin.get()).as_f32();
        start(view, SftpAction::ResizeColumns(side, column.resized(drag.widths, offset)), window, cx);
    });
    let id = format!("sftp-resize-{}-{column:?}", side.id_prefix());
    div()
        .id(SharedString::from(format!("{id}-{tab_id}")))
        .debug_selector(move || id.clone())
        .absolute()
        .right_0()
        .top_0()
        .bottom_0()
        .w(px(4.))
        .cursor_col_resize()
        .hover(move |style| style.bg(color.alpha(0.5)))
        .on_mouse_down(MouseButton::Left, move |event, _, cx| {
            origin.set(event.position.x);
            cx.stop_propagation();
        })
        .on_click(|_, _, cx| cx.stop_propagation())
        .on_drag(drag, move |drag, _, window, cx| {
            first_move(drag, window, cx);
            cx.new(|_| EmptyView)
        })
        .on_drag_move(cx.listener(move |view, event: &DragMoveEvent<ColumnDrag>, window, cx| {
            let drag = event.drag(cx);
            if drag.side == side && drag.column == column && drag.tab_id == tab_id {
                let offset = (event.event.position.x - drag.origin.get()).as_f32();
                let next = column.resized(drag.widths, offset);
                on_action(view, SftpAction::ResizeColumns(side, next), window, cx);
            }
        }))
}

/// Places a list cell on its column track. The file list uses Electron's grid tracks
/// (`buildSftpColumnTemplate`): `minmax(min, fr)` becomes a zero-basis flex item that grows by
/// `fr`. The terminal sidebar keeps its fixed widths.
pub(super) fn column_track<E: Styled>(el: E, side: SftpPaneSide, widths: ColumnWidths, column: SftpColumnKey) -> E {
    if side == SftpPaneSide::Sidebar {
        return match column {
            SftpColumnKey::Name => el.flex_1().min_w(px(120.0)),
            SftpColumnKey::Modified => el.w(px(COL_MODIFIED_W)).flex_shrink_0(),
            SftpColumnKey::Size => el.w(px(COL_SIZE_W)).flex_shrink_0(),
            SftpColumnKey::Type => el.w(px(COL_KIND_W)).flex_shrink_0(),
            SftpColumnKey::Owner => el.w(px(COL_OWNER_W)).flex_shrink_0(),
        };
    }
    el.flex_grow(column.track_fr(&widths))
        .flex_basis(px(0.0))
        .min_w(px(column.track_min_px()))
}


#[cfg(all(test, feature = "ui-tests"))]
mod root_tests;
