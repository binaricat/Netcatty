use super::*;

/// Format the official Git changes chip label (`ComposeGitChangesChip.tsx:16-36` +
/// `TerminalComposeBar.gitBranch.test.tsx:71`): `"Clean"` or `"N files · +add −del"`.
pub fn format_git_changes_chip_label(files: usize, additions: usize, deletions: usize) -> String {
    localized_git_changes(netcatty_ui::i18n::Messages::for_locale("en"),files,additions,deletions)
}

pub(super) fn localized_git_changes(messages:netcatty_ui::i18n::Messages, files:usize, additions:usize, deletions:usize)->String {
    if files==0 { return messages.text("terminal.gitChanges.clean").into(); }
    messages.with_numbers(|numbers|{
        use netcatty_ui::i18n::PluralCategory;
        let key=match numbers.cardinal(files) {
            PluralCategory::One=>"terminal.gitChanges.files.one",PluralCategory::Few=>"terminal.gitChanges.files.few",
            PluralCategory::Many=>"terminal.gitChanges.files.many",_=>"terminal.gitChanges.files.other",
        };
        let files=messages.format(key,&[("count",&numbers.integer(files))]);
        format!("{files} · +{} −{}",numbers.integer(additions),numbers.integer(deletions))
    })
}

/// Render the exact 1:1 3-band docked `TerminalComposeBar` (`components/terminal/TerminalComposeBar.tsx`
/// + `ComposeDirectoryPicker.tsx` + `ComposeGitBranchChip.tsx` + `ComposeGitChangesChip.tsx`):
/// - Band 1: 6px top `ns-resize` drag handle with centered `GripHorizontal`
/// - Band 2: 30px Context Chips (Directory, Git Branch, Git Changes) + Pinned Snippets + `+` Manage button
/// - Band 3: Left `Radio` broadcast send-target toggle + borderless transparent `Textarea` + right `X` close
#[allow(clippy::too_many_arguments)]
pub fn render_compose_bar<F>(
    compose: &ComposeState,
    compose_input: &Entity<TextareaState>,
    cwd: Option<&str>,
    broadcast: BroadcastScope,
    open_popover: Option<ComposePopoverKind>,
    colors: &TerminalChromeColors,
    on_action: F,
) -> AnyElement
where
    F: Fn(TerminalChromeAction, &mut Window, &mut App) + Clone + 'static,
{
    render_compose_bar_localized(compose,compose_input,cwd,broadcast,open_popover,colors,None,netcatty_ui::i18n::Messages::for_locale("en"),on_action)
}

pub(crate) fn render_compose_bar_localized<F>(
    compose: &ComposeState,
    compose_input: &Entity<TextareaState>,
    cwd: Option<&str>,
    broadcast: BroadcastScope,
    open_popover: Option<ComposePopoverKind>,
    colors: &TerminalChromeColors,
    pickers: Option<&compose_picker::Pickers>,
    messages:netcatty_ui::i18n::Messages,
    on_action: F,
) -> AnyElement
where
    F: Fn(TerminalChromeAction, &mut Window, &mut App) + Clone + 'static,
{
    let ComposePalette {
        chip: chip_bg, chip_hover: chip_hover_bg, border: chip_border, hover: hover_bg, muted: muted_fg,
    } = ComposePalette::new(colors.surface_fg, colors.surface_bg);
    let surface_fg = colors.surface_fg;
    let surface_bg = colors.surface_bg;
    // Both source buttons use a 2px currentColor outline with a 2px offset.
    let picker_focus = move |style: gpui_kit::StyleRefinement| {
        style.shadow(vec![
            gpui_kit::BoxShadow::new(px(0.), px(0.), surface_fg).spread_radius(px(4.)),
            gpui_kit::BoxShadow::new(px(0.), px(0.), surface_bg).spread_radius(px(2.)),
        ])
    };
    let amber = hex_rgb(0xffb900);

    let effective_cwd = cwd.or(compose.last_confirmed_cwd.as_deref());
    let dir_label = effective_cwd.map(|path| format_directory_chip_label(Some(path),compose.cwd_home.as_deref())).unwrap_or_else(||messages.text("terminal.directory.unknown").into());

    let is_broadcast_active = broadcast != BroadcastScope::Off;
    let sending_to_all = compose.sends_to_peers(broadcast);

    let on_resize = on_action.clone();
    let on_dir = on_action.clone();
    let on_branch = on_action.clone();
    let on_manage = on_action.clone();
    let on_target = on_action.clone();
    let on_background_ctx = on_action.clone();
    let on_textarea_ctx = on_action.clone();
    let editor_for_escape = compose_input.clone();
    let on_esc = on_action.clone();
    let on_close = on_action.clone();

    // Band 1: 6px top drag-resize handle (`TerminalComposeBar.tsx:860-874`)
    let resize_handle = div()
        .id("compose-resize-handle")
        .debug_selector(||"compose-resize-handle".into())
        .role(gpui_kit::Role::Splitter)
        .aria_orientation(gpui_kit::Orientation::Horizontal)
        .aria_label(messages.text("terminal.composeBar.resize"))
        .w_full()
        .h(px(6.0))
        .flex_shrink_0()
        .cursor_ns_resize()
        .flex()
        .items_center()
        .justify_center()
        .on_mouse_down(gpui_kit::MouseButton::Left, move |ev, window, cx| {
            cx.stop_propagation();
            on_resize(
                TerminalChromeAction::StartComposeResize(ev.position.y),
                window,
                cx,
            );
        })
        .child(Icon::new(IconName::GripHorizontal).size(px(12.0)));

    let transparent=hover_bg.opacity(0.);
    let resize_handle = compose_hover::ComposeHover::new("compose-grip-opacity",resize_handle,(muted_fg.opacity(0.),muted_fg.opacity(0.6)),(transparent,transparent));

    // Band 2: 30px Context Chips + Pinned Snippets strip (`TerminalComposeBar.tsx:876-983`)
    let mut top_bar = div()
        .w_full()
        .h(px(30.0))
        .flex_shrink_0()
        .px(px(8.0))
        .flex()
        .items_center()
        .gap(px(6.0));

    let pinned = compose.resolved_pinned_snippets();
    if compose.context_chips_enabled {
        let dir_icon = if compose.directory_change_pending {
            Icon::new(IconName::LoaderCircle)
                .size(px(12.0))
                .with_animation(
                    "compose-dir-spin",
                    Animation::new(Duration::from_millis(850)).repeat(),
                    |icon, delta| icon.transform(Transformation::rotate(percentage(delta))),
                )
                .into_any_element()
        } else {
            Icon::new(IconName::Folder)
                .size(px(12.0))
                .into_any_element()
        };

        let directory_pending=compose.context_write_pending;
        let directory_open=open_popover==Some(ComposePopoverKind::DirectoryPicker);
        let directory_title=effective_cwd.map(directory_display_name).unwrap_or_else(||messages.text("terminal.directory.unknown").into());
        let dir_chip = div().id("compose-directory-chip").debug_selector(||"compose-directory-chip".into()).role(gpui_kit::Role::Button)
            .when(!directory_pending, |button| button.tab_index(0).focus_visible(picker_focus))
            .relative()
            .when_some(pickers, |chip, pickers| chip.child(compose_picker::measure(&pickers.directory.trigger_bounds, px(1.))))
            .aria_label(messages.format("terminal.directory.open",&[("path",&dir_label)]))
            .when(!directory_open,|d|d.tooltip(move|w,cx|gpui_kit::component::tooltip::Tooltip::new(directory_title.clone()).build(w,cx)))
            .when(directory_pending,|d|d.opacity(0.6))
            .h(px(24.0))
            .max_w(px(220.0))
            .min_w_0()
            .px(px(8.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(chip_border)
            .bg(chip_bg)
            .flex()
            .items_center()
            .gap(px(6.0))
            .font_family("JetBrains Mono")
            .text_size(px(11.0))
            .text_color(colors.surface_fg)
            .cursor_pointer()
            .hover(move |s| s.bg(chip_hover_bg))
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                if directory_pending{return;}
                on_dir(
                    TerminalChromeAction::ToggleComposePopover(ComposePopoverKind::DirectoryPicker),
                    window,
                    cx,
                );
            })
            .child(div().flex_shrink_0().child(dir_icon))
            .child(div().min_w_0().truncate().child(SharedString::from(dir_label)))
            .child(
                div()
                    .flex_shrink_0()
                    .text_color(surface_fg.opacity(0.6))
                    .child(Icon::new(IconName::ChevronDown).size(px(10.0))),
            ).a11y_disabled(directory_pending);
        top_bar = top_bar.child(div().id("compose-directory-context").role(gpui_kit::Role::Group).aria_label("Context Chips").max_w(relative(0.45)).min_w_0().flex().items_center().flex_shrink_0().child(dir_chip));

        if let Some(branch) = &compose.git_branch {
            let branch_title=messages.format(if compose.git_detached {"terminal.gitBranch.detached"}else{"terminal.gitBranch.current"},&[("value",branch)]);
            let branch_chip = div().id("compose-git-branch").aria_label(branch_title.clone())
                .tab_index(0).focus_visible(picker_focus)
                .tooltip(move|w,cx|gpui_kit::component::tooltip::Tooltip::new(branch_title.clone()).build(w,cx)).role(gpui_kit::Role::Button)
                .debug_selector(||"compose-git-branch".into()).relative().when_some(pickers,|d,p|d.child(compose_picker::measure(&p.branches.trigger, px(1.))))
                .h(px(24.0))
                .max_w(px(180.0))
                .min_w_0()
                .px(px(8.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(chip_border)
                .bg(chip_bg)
                .flex()
                .items_center()
                .gap(px(6.0))
                .font_family("JetBrains Mono")
            .text_size(px(11.0))
                .text_color(colors.surface_fg)
                .cursor_pointer()
                .hover(move |s| s.bg(chip_hover_bg))
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    on_branch(
                        TerminalChromeAction::ToggleComposePopover(
                            ComposePopoverKind::GitBranchPicker,
                        ),
                        window,
                        cx,
                    );
                })
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(surface_fg)
                        .child(gpui_kit::svg().path("icons/compose-git-branch.svg").size(px(12.)).text_color(surface_fg)),
                )
                .child(div().min_w_0().truncate().child(SharedString::from(branch.clone())))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(surface_fg.opacity(0.6))
                        .child(Icon::new(IconName::ChevronDown).size(px(10.0))),
                );
            top_bar = top_bar.child(div().min_w_0().max_w(relative(0.35)).flex().items_center().child(branch_chip));

            let changes_label=if compose.git_changes_loading {messages.text("terminal.gitChanges.loading").to_owned()}
                else if compose.changes_available {localized_git_changes(messages,compose.git_dirty_count,compose.git_additions,compose.git_deletions)}
                else {messages.text("terminal.gitChanges.unavailable").to_owned()};
            let changes_title=messages.format("terminal.gitChanges.label",&[("value",&changes_label)]);
            let changes_icon = if compose.git_changes_loading {
                Icon::new(IconName::LoaderCircle)
                    .size(px(12.0))
                    .with_animation(
                        "compose-git-changes-spin",
                        Animation::new(Duration::from_millis(850)).repeat(),
                        |icon, delta| icon.transform(Transformation::rotate(percentage(delta))),
                    )
                    .into_any_element()
            } else {
                gpui_kit::svg().path("icons/compose-file-diff.svg").size(px(12.)).text_color(surface_fg).into_any_element()
            };
            let changes_chip = div().id("compose-git-changes").debug_selector(||"compose-git-changes".into()).role(gpui_kit::Role::Group).aria_label(changes_title.clone())
                .tooltip(move|w,cx|gpui_kit::component::tooltip::Tooltip::new(changes_title.clone()).build(w,cx))
                .h(px(24.0))
                .max_w(px(220.0))
                .min_w_0()
                .px(px(8.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(chip_border)
                .bg(chip_bg)
                .flex()
                .items_center()
                .gap(px(6.0))
                .font_family("JetBrains Mono")
            .text_size(px(11.0))
                .text_color(surface_fg)
                .child(div().flex_shrink_0().child(changes_icon))
                .child(div().min_w_0().truncate().child(SharedString::from(changes_label)));
            if compose.context_worktree.is_some() || compose.changes_available {top_bar = top_bar.child(div().min_w_0().max_w(relative(0.40)).flex().items_center().child(changes_chip));}
        }

        // Subtle divider between context chips and pinned snippets
        if !pinned.is_empty() {
            top_bar = top_bar.child(div().h(px(14.0)).w(px(1.0)).flex_shrink_0().bg(chip_border));
        }
    }

    // Horizontal pinned snippet chips strip (`TerminalComposeBar.tsx:916-965`)
    let strip = snippet_strip::render(pinned,compose.quick_drag.as_ref(),messages, colors, on_action.clone());

    let manage_open = open_popover == Some(ComposePopoverKind::ManageSnippets);
    let manage_btn = div().id("compose-manage-snippets").role(gpui_kit::Role::Button).aria_label(messages.text("terminal.composeBar.manageSnippets")).debug_selector(||"compose-manage-snippets".into()).relative().when_some(pickers,|d,p|d.child(compose_picker::measure(&p.manager, px(0.))))
        .when_some(pickers.and_then(|p| p.manager_focus.as_ref()), |btn, focus| {
            btn.track_focus(focus).focus_visible(move |s| s.border_1().border_color(surface_fg))
        })
        .when(!manage_open, |btn|btn.tooltip(|w,cx|gpui_kit::component::tooltip::Tooltip::new(netcatty_ui::i18n::Messages::current(cx).text("terminal.composeBar.manageSnippets")).build(w,cx)))
        .h(px(24.0))
        .w(px(24.0))
        .flex_shrink_0()
        .rounded(px(4.0))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            on_manage(
                TerminalChromeAction::ToggleComposePopover(ComposePopoverKind::ManageSnippets),
                window,
                cx,
            );
        });
    let manage_btn = compose_hover::ComposeHover::new("compose-manage-colors", manage_btn.child(Icon::new(IconName::Plus).size(px(12.0))), (muted_fg,surface_fg), (transparent,hover_bg));

    top_bar = top_bar.child(strip).child(manage_btn);

    // Band 3: Composer Input Row (`TerminalComposeBar.tsx:985-1071`)
    // Left Radio broadcast send-target toggle (`amber-400` + pulse ONLY when broadcasting to all!)
    let radio_icon = if sending_to_all {
        let easing=gpui_kit::base::animation::cubic_bezier(0.4,0.,0.6,1.);
        Icon::new(IconName::Radio)
            .size(px(14.))
            .text_color(amber)
            .with_animation("compose-broadcast-pulse",Animation::new(Duration::from_secs(2)).repeat(),move |icon,t| {
                let pulse=if t<0.5 {easing(2.*t)} else {1.-easing(2.*t-1.)};
                icon.opacity(1.-0.5*pulse)
            }).into_any_element()
    } else {Icon::new(IconName::Radio).size(px(14.)).into_any_element()};

    let broadcast_toggle = div()
        .id("compose-send-target")
        .debug_selector(|| "compose-send-target".into())
        .role(gpui_kit::Role::Button)
        .aria_toggled(sending_to_all.into())
        .aria_label(messages.text(if sending_to_all {"terminal.composeBar.sendToAll"} else {"terminal.composeBar.sendToActive"}))
        .tooltip(move |w,cx|gpui_kit::component::tooltip::Tooltip::new(messages.text(if sending_to_all {"terminal.composeBar.broadcasting"} else {"terminal.composeBar.sendToActive"})).build(w,cx))
        .pt(px(2.0))
        .flex_shrink_0()
        .rounded(px(6.4))
        .flex()
        .items_center()
        .justify_center()
        .text_color(if sending_to_all { amber } else { muted_fg })
        .cursor_pointer()
        .on_mouse_down(gpui_kit::MouseButton::Left, |_,window,_|window.prevent_default())
        .on_click(move |_,window,cx|{
            cx.stop_propagation();
            on_target(TerminalChromeAction::ToggleComposeSendTarget, window, cx);
        })
        .child(radio_icon);

    // Center borderless transparent multi-line Textarea (`bg-transparent border-0 text-xs font-mono`)
    let textarea_wrap = div()
        .id("compose-command-input")
        .debug_selector(|| "compose-command-input".into())
        .flex_1()
        .min_w_0()
        .h_full()
        .text_xs()
        .text_color(colors.surface_fg)
        .capture_any_mouse_down(move |event, window, cx| {
            if event.button != gpui_kit::MouseButton::Right {return;}
            cx.stop_propagation();
            window.prevent_default();
            on_textarea_ctx(TerminalChromeAction::OpenComposeContext(ComposeMenuAnchor {
                position:event.position, in_input:true
            }), window,cx);
        })
        .relative()
        .child(input_placeholder::before_input_paint(compose_input.clone(), surface_fg, input_placeholder::COMPOSE))
        .child(Textarea::new(compose_input).readonly(compose.branch_draft_status==Some(crate::engine::BranchDraftStatus::Sending)).appearance(false).bordered(false)
            .h_full().p_0().font_family("JetBrains Mono").text_size(px(12.0))
            .line_height(px(19.5)).text_color(surface_fg));

    // Right X close button (`h-6 w-6 rounded-md`, 12px)
    let close_btn = div()
        .id("compose-close")
        .debug_selector(||"compose-close".into())
        .role(gpui_kit::Role::Button)
        .aria_label(messages.text("terminal.composeBar.close"))
        .tooltip(move |w,cx|gpui_kit::component::tooltip::Tooltip::new(messages.text("terminal.composeBar.close")).build(w,cx))
        .h(px(24.0))
        .w(px(24.0))
        .flex_shrink_0()
        .rounded(px(8.4))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            on_close(TerminalChromeAction::CloseCompose, window, cx);
        })
        .child(Icon::new(IconName::X).size(px(12.0)));

    let close_btn = compose_hover::ComposeHover::new("compose-close-colors",close_btn,(muted_fg,surface_fg),(transparent,hover_bg));

    let input_row=div().flex_1().min_h_0().w_full().flex().items_start().gap(px(6.))
        .when(compose.can_toggle_target || sending_to_all, |row| row.child(broadcast_toggle))
        .child(textarea_wrap).child(close_btn);
    let notice=compose.context_notice.clone().or_else(||compose.branch_draft_status
        .and_then(|status|status.message()).map(|key|messages.text(key).to_owned()));
    let input_area=div().flex_1().min_h_0().w_full().px(px(12.)).pt(px(6.)).pb(px(8.))
        .flex().flex_col().child(input_row)
        .when_some(notice,|el,message|el.child(div().debug_selector(||"compose-draft-status".into())
            .flex_shrink_0().px(px(8.)).text_size(px(11.)).text_color(muted_fg).child(message)));

    div()
        .debug_selector(|| "terminal-compose-bar".into())
        .w_full()
        .h(px(compose.height_px))
        .flex_shrink_0()
        .border_t_1()
        .border_color(chip_border)
        .bg(colors.surface_bg)
        .flex()
        .flex_col()
        .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(gpui_kit::MouseButton::Right, move |event,window,cx| {
            window.prevent_default();
            cx.stop_propagation();
            if is_broadcast_active || sending_to_all {
                on_background_ctx(TerminalChromeAction::OpenComposeContext(ComposeMenuAnchor {
                    position:event.position,in_input:false
                }),window,cx);
            }
        })
        .on_key_down(move |ev, window, cx| {
            if ev.keystroke.key.eq_ignore_ascii_case("escape") {
                cx.stop_propagation();
                if editor_for_escape.read(cx).is_composing() {return;}
                on_esc(TerminalChromeAction::CloseCompose, window, cx);
            }
        })
        .child(resize_handle)
        .child(top_bar)
        .child(input_area)
        .into_any_element()
}

/// Render the active deferred Compose Bar popover (`ComposeDirectoryPicker`, `ComposeGitBranchChip`,
/// `Manage Quick Snippets`, or `BroadcastMenu`) with outside-click backdrop & `Esc` dismiss.
#[allow(clippy::too_many_arguments)]
pub fn render_compose_popover<F>(
    kind: ComposePopoverKind,
    compose: &ComposeState,
    scope: BroadcastScope,
    cwd: Option<&str>,
    filter_input: Option<&Entity<InputState>>,
    filter_query: &str,
    colors: &TerminalChromeColors,
    on_action: F,
) -> AnyElement
where
    F: Fn(TerminalChromeAction, &mut Window, &mut App) + Clone + 'static,
{
    render_compose_popover_localized(kind,None,None,compose,scope,cwd,filter_input,filter_query,colors,
        netcatty_ui::i18n::Messages::for_locale("en"),on_action)
}

pub(crate) fn render_compose_popover_localized<F>(
    kind: ComposePopoverKind,
    anchor: Option<ComposeMenuAnchor>,
    pickers:Option<&compose_picker::Pickers>,
    compose: &ComposeState,
    scope: BroadcastScope,
    cwd: Option<&str>,
    filter_input: Option<&Entity<InputState>>,
    filter_query: &str,
    colors: &TerminalChromeColors,
    messages:netcatty_ui::i18n::Messages,
    on_action: F,
) -> AnyElement
where
    F: Fn(TerminalChromeAction, &mut Window, &mut App) + Clone + 'static,
{
    let surface_fg = colors.surface_fg;
    let on_esc = on_action.clone();
    let outside = on_action.clone();
    let trigger = pickers.map(|p| p.manager.clone()).unwrap_or_default();
    let tracked = trigger.clone();

    let popover_card = match kind {
        ComposePopoverKind::DirectoryPicker => {
            let mut fallback=directory_picker::DirectoryNavigation::default();
            let nav=pickers.map(|p|&p.directory).unwrap_or_else(||{fallback.update(compose,cwd,filter_query);&fallback});
            return directory_picker::render(nav,compose,cwd,filter_input,filter_query,colors,messages,on_action);
        }
        ComposePopoverKind::GitBranchPicker => {
            let mut fallback=compose_picker::BranchNavigation::default();
            let nav=pickers.map(|p|&p.branches).unwrap_or_else(||{fallback.update(compose,filter_query);&fallback});
            return compose_picker::branches(nav,compose,filter_input,filter_query,colors,messages,on_action);
        }
        ComposePopoverKind::ManageSnippets => {
            let pinned=compose.effective_pinned_ids();
            let visible_count=compose.resolved_pinned_snippets().len();
            let all=&compose.available_snippets;
            let filtered=filter_compose_bar_snippets(all,filter_query);
            let ComposePalette {
                chip: chip_bg, hover: hover_bg, border: edge, chip_hover: selected_bg, muted,
            } = ComposePalette::new(colors.surface_fg, colors.surface_bg);
            let nav = pickers.and_then(|p| p.quick.as_ref());
            let traversal = nav.map(|nav| nav.traversal(&filtered));
            let mut rows=div().id("quick-list").debug_selector(||"quick-list".into())
                .when_some(nav, |rows,nav| rows.track_scroll(&nav.scroll)).max_h(px(208.)).overflow_y_scroll().flex().flex_col().p(px(4.));
            if filtered.is_empty(){
                rows=rows.child(div().debug_selector(||"quick-empty".into()).w_full().text_center().px(px(8.)).py(px(12.)).text_size(px(11.)).line_height(px(16.5)).text_color(muted)
                    .child(messages.text(if all.is_empty(){"terminal.toolbar.noSnippets"}else{"terminal.composeBar.noMatchingSnippets"})));
            }
            for snippet in filtered {
                let is_pinned=pinned.contains(&snippet.id); let id=snippet.id;let on_pin=on_action.clone();
                let debug=id.clone();
                rows=rows.child(div().id(SharedString::from(format!("quick-option-{id}"))).debug_selector(||format!("quick-option-{debug}"))
                    .role(gpui_kit::Role::Button)
                    .aria_label(snippet.label.clone())
                    .when_some(nav.and_then(|nav|nav.rows.get(&id)),|row,focus| {
                        row.track_focus(focus).focus_visible(move |s| s.bg(surface_fg.opacity(0.22)))
                    })
                    .w_full().flex_shrink_0().px(px(8.)).py(px(6.)).rounded(px(4.)).flex().items_center().gap(px(8.))
                    .cursor_pointer().when(is_pinned,|s|s.bg(selected_bg)).when(!is_pinned,|s|s.hover(move|s|s.bg(hover_bg)))
                    .on_click(move|_,w,cx|{cx.stop_propagation();on_pin(TerminalChromeAction::TogglePinComposeSnippet(id.clone()),w,cx)})
                     .child(if is_pinned {
                        gpui_kit::svg().path("icons/quick-snippet-pinned.svg").size(px(11.)).text_color(surface_fg).into_any_element()
                    } else {div().text_color(muted).child(Icon::new(IconName::Pin).size(px(11.))).into_any_element()})
                    .child(div().min_w_0().truncate().font_family("JetBrains Mono").text_size(px(11.)).line_height(px(16.5)).child(snippet.label)));
            }
            let mut header=div().px(px(10.)).py(px(8.)).border_b_1().border_color(edge)
                .flex().flex_col().gap(px(6.)).child(div().debug_selector(||"quick-heading".into()).text_size(px(11.)).line_height(px(16.5)).font_weight(FontWeight::SEMIBOLD).child(messages.text("terminal.composeBar.manageSnippets")));
            if let Some(input)=filter_input {
                header=header.child(div().debug_selector(||"quick-search".into()).h(px(28.)).bg(chip_bg).rounded(px(4.)).flex().items_center().gap(px(6.)).px(px(8.))
                    .child(div().text_color(muted).child(Icon::new(IconName::Search).size(px(11.))))
                    .child(div().flex_1().min_w_0().font_family("JetBrains Mono").text_size(px(11.)).child(Input::new(input).appearance(false).bordered(false).p_0().h(px(16.5)).font_family("JetBrains Mono").text_size(px(11.)).line_height(px(16.5)))));
            }
            div().id("quick-manager").debug_selector(||"quick-manager".into()).w_full().rounded(px(8.4)).occlude()
                .when_some(traversal, |card, bind| bind(card))
                .on_mouse_down_out(move|e,w,cx|if !tracked.get().is_some_and(|b|b.contains(&e.position)){outside(TerminalChromeAction::DismissComposeOutside,w,cx)})
                .border_1().border_color(edge).bg(colors.surface_bg).text_color(surface_fg).shadow_lg().flex().flex_col()
                .on_mouse_down(gpui_kit::MouseButton::Left,|_,_,cx|cx.stop_propagation())
                .on_mouse_down(gpui_kit::MouseButton::Right,|_,_,cx|cx.stop_propagation())
                .capture_key_down(move|ev,w,cx|if ev.keystroke.key=="escape"{cx.stop_propagation();on_esc(TerminalChromeAction::CloseComposePopover,w,cx)})
                .child(header).child(rows).when(visible_count>0, |card|card.child(div().px(px(10.)).py(px(6.)).border_t_1().border_color(edge)
                .text_size(px(10.)).line_height(px(15.)).text_color(muted).child(messages.format("terminal.composeBar.pinnedCount",&[("count",&visible_count.to_string())]))))
        }
        ComposePopoverKind::BroadcastMenu => {
            return compose_menu::render(
                anchor.unwrap_or(ComposeMenuAnchor{position:gpui_kit::point(px(12.),px(12.)),in_input:false}),
                scope!=BroadcastScope::Off || compose.sends_to_peers(scope),
                compose.allow_broadcast_during_password,colors,messages,on_action,
            );
        }
    };

    compose_picker::popup(&trigger,288.,true,popover_card)
}

pub(super) fn render_popover_search_box(
    input: &Entity<InputState>,
    colors: &TerminalChromeColors,
) -> AnyElement {
    div()
        .w_full()
        .h(px(26.0))
        .px(px(8.0))
        .rounded(px(6.0))
        .border_1()
        .border_color(colors.border)
        .bg(colors.surface_bg)
        .flex()
        .items_center()
        .gap(px(6.0))
        .text_xs()
        .text_color(colors.surface_fg)
        .child(
            div()
                .flex_shrink_0()
                .text_color(colors.muted_fg)
                .child(Icon::new(IconName::Search).size(px(12.0))),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(Input::new(input).appearance(false)),
        )
        .into_any_element()
}

