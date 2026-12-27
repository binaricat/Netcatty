use super::super::state::TmuxPrompt;
use super::*;
use gpui_kit::component::tooltip::Tooltip;
use netcatty_ui::prelude::{NcButton, NcButtonVariant, NcCodeEditor, NcDialog};

pub(super) fn prompt_button(
    tokens: &NetcattyTokens,
    id: String,
    icon: IconName,
    label: &'static str,
    prompt: TmuxPrompt,
    busy: bool,
    dispatch: SidePanelDispatcher,
) -> AnyElement {
    let danger = matches!(
        prompt,
        TmuxPrompt::KillSession(_) | TmuxPrompt::KillWindow(..)
    );
    let muted = tokens.muted_foreground;
    let hover = tokens.secondary;
    let foreground = if danger {
        rgb(ROSE_500).into()
    } else {
        tokens.foreground
    };
    div()
        .id(SharedString::from(id.clone()))
        .debug_selector(move || id.clone())
        .size(px(24.))
        .rounded_full()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .text_color(muted)
        .tooltip(move |w, cx| Tooltip::new(label).build(w, cx))
        .when(busy, |el| el.opacity(0.4))
        .when(!busy, |el| {
            el.cursor_pointer()
                .hover(move |s| s.bg(hover).text_color(foreground))
        })
        .on_click(move |_, w, cx| {
            cx.stop_propagation();
            if !busy {
                dispatch(SidePanelAction::SystemTmuxPrompt(prompt.clone()), w, cx);
            }
        })
        .child(Icon::new(icon).size(px(12.)))
        .into_any_element()
}

pub(super) fn dialog(
    state: &SystemManagerPanelState,
    tokens: &NetcattyTokens,
    dispatch: SidePanelDispatcher,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
        let input_owner = window.window_handle().window_id();
    let prompt = state.tmux_prompt.as_ref()?;
    let source = state.source_attempt?;
    let m = crate::chrome::i18n::Messages::current(cx);
    let ui = to_ui_tokens(tokens);
    let (title, confirm, text, description, target) = match prompt {
        TmuxPrompt::NewSession => (
            "systemManager.tmux.newSessionTitle",
            "common.create",
            Some("systemManager.tmux.newSessionName"),
            Some("systemManager.tmux.newSessionDesc"),
            "",
        ),
        TmuxPrompt::RenameSession(n) => (
            "systemManager.tmux.renameSessionPrompt",
            "common.rename",
            Some("systemManager.tmux.newSessionName"),
            None,
            n.as_str(),
        ),
        TmuxPrompt::NewWindow(n) => (
            "systemManager.tmux.newWindow",
            "common.create",
            Some("systemManager.tmux.windowName"),
            None,
            n.as_str(),
        ),
        TmuxPrompt::RenameWindow(_, _, n) => (
            "systemManager.tmux.renameWindowPrompt",
            "common.rename",
            Some("systemManager.tmux.windowName"),
            None,
            n.as_str(),
        ),
        TmuxPrompt::KillSession(n) => (
            "systemManager.tmux.killSession",
            "systemManager.tmux.killSession",
            None,
            Some("systemManager.tmux.confirmKillSession"),
            n.as_str(),
        ),
        TmuxPrompt::DetachSession(n) => (
            "systemManager.tmux.detach",
            "systemManager.tmux.detach",
            None,
            Some("systemManager.tmux.confirmDetachSession"),
            n.as_str(),
        ),
        TmuxPrompt::KillWindow(_, _, n) => (
            "systemManager.tmux.killWindow",
            "systemManager.tmux.killWindow",
            None,
            Some("systemManager.tmux.confirmKillWindow"),
            n.as_str(),
        ),
    };
    let owner = prompt.session().unwrap_or("");
    let busy = state.tmux_busy.contains(owner);
    let name_key = format!("sp.tmux.{source}.name");
    let key = format!("sp.tmux.{source}.command");
    let mut content = div().flex().flex_col().gap(px(8.)).text_size(px(12.));
    if let Some(label) = text {
        let input = UiInputRegistry::ensure(
            &name_key,
            prompt.initial_text().unwrap_or_default(),
            m.text(label),
            window,
            cx,
        );
        content = content.child(m.text(label)).child(
            div()
                .debug_selector(|| "sp-tmux-name".into())
                .child(NcInput::new(&input, &ui).disabled(busy)),
        );
    }
    let create = matches!(prompt, TmuxPrompt::NewSession);
    if create {
        let input = UiInputRegistry::ensure_code_editor(&key, "", "bash", false, window, cx);
        use netcatty_ui::controls::{NcSegmentItem, NcSegmentedControl};
        let run = dispatch.clone();
        let tabs = NcSegmentedControl::new(
            "sp-tmux",
            vec![
                NcSegmentItem::new("custom", m.text("systemManager.tmux.newSessionTabCustom")),
                NcSegmentItem::new("snippets", m.text("systemManager.tmux.newSessionTabSnippet")),
            ],
            if state.tmux_snippet_mode { "snippets" } else { "custom" },
            &ui,
        )
        .compact_tabs_layout(2.)
        .track(ui.muted.alpha(0.5))
        .on_select(move |id, w, cx| {
            run(SidePanelAction::SystemTmuxSnippetMode(id.as_ref() == "snippets"), w, cx)
        });
        content = content.child(tabs);
        let mut panel = netcatty_ui::controls::tab_panel("tmux-command-panel")
            .flex().flex_col().gap(px(8.));
        if state.tmux_snippet_mode {
            let qid = format!("sp.tmux.{source}.search");
            let search =
                UiInputRegistry::ensure(&qid, "", m.text("common.searchPlaceholder"), window, cx);
            let q = UiInputRegistry::value(input_owner, &qid, cx).trim().to_lowercase();
            let mut list = div()
                .id("sp-tmux-snippet-list")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll();
            let mut count = 0;
            for snippet in &state.tmux_snippets {
                if ![&snippet.name, &snippet.code, &snippet.package_path]
                    .iter()
                    .any(|str| str.to_lowercase().contains(&q))
                {
                    continue;
                }
                let run = dispatch.clone();
                let id = snippet.id.clone();
                let row = format!("sp-tmux-snippet-{id}");
                list = list.child(
                    div()
                        .id(SharedString::from(row.clone()))
                        .debug_selector(move || row.clone())
                        .p(px(6.))
                        .cursor_pointer()
                        .when(
                            state.tmux_selected_snippet.as_ref() == Some(&id)
                                && UiInputRegistry::value(input_owner, &key, cx) == snippet.code,
                            |el| el.bg(tokens.secondary),
                        )
                        .on_click(move |_, w, cx| {
                            run(SidePanelAction::SystemTmuxSelectSnippet(id.clone()), w, cx)
                        })
                        .child(div().truncate().child(snippet.name.clone()))
                        .child(
                            div()
                                .text_size(px(10.))
                                .text_color(tokens.muted_foreground)
                                .truncate()
                                .child(snippet.code.clone()),
                        ),
                );
                count += 1;
            }
            if count == 0 {
                list = list.child(m.text("common.noResultsFound"));
            }
            panel = panel.child(
                div()
                    .h(px(240.))
                    .flex()
                    .flex_col()
                    .child(NcInput::new(&search, &ui))
                    .child(list),
            );
            if let Some(selected) = state.tmux_selected_snippet.as_ref().and_then(|id| {
                state
                    .tmux_snippets
                    .iter()
                    .find(|s| &s.id == id && s.code == UiInputRegistry::value(input_owner, &key, cx))
            }) {
                panel = panel.child(
                    div()
                        .text_size(px(11.))
                        .text_color(tokens.muted_foreground)
                        .child(m.format(
                            "systemManager.tmux.selectedSnippet",
                            &[("label", &selected.name)],
                        )),
                );
            }
        } else {
            panel = panel
                .child(m.text("systemManager.tmux.newSessionCommand"))
                .child(
                    div()
                        .id("tmux-startup-editor")
                        .on_mouse_down(MouseButton::Left, {
                            let key = key.clone();
                            move |_, w, cx| {
                                if !busy {
                                    UiInputRegistry::focus(&key, w, cx)
                                }
                            }
                        })
                        .debug_selector(|| "sp-tmux-command".into())
                        .h(px(150.))
                        .child(NcCodeEditor::new(&input, &ui).h(150.).disabled(busy)),
                )
                .child(m.text("systemManager.tmux.newSessionCommandHint"));
        }
        content = content.child(panel);
    }
    if let Some(err) = state.tmux_action_errors.get(owner) {
        content = content.child(div().text_color(rgb(ROSE_500)).child(err.clone()));
    }
    let cancel = dispatch.clone();
    let close = dispatch.clone();
    let shortcut = dispatch.clone();
    if create {
        content = content.capture_key_down(move |e, w, cx| {
            if !busy
                && e.keystroke.key == "enter"
                && (e.keystroke.modifiers.platform || e.keystroke.modifiers.control)
            {
                cx.stop_propagation();
                shortcut(SidePanelAction::SystemTmuxSubmit, w, cx);
            }
        });
    }
    let required = text.is_some() && !matches!(prompt, TmuxPrompt::NewWindow(_));
    let disabled = busy || (required && UiInputRegistry::value(input_owner, &name_key, cx).trim().is_empty());
    let cancel_btn = NcButton::new("tmux-cancel-button", &ui)
        .variant(NcButtonVariant::Outline)
        .label(m.text("common.cancel"))
        .disabled(busy)
        .on_click(move |_, w, cx| cancel(SidePanelAction::SystemTmuxCancel, w, cx));
    let submit = NcButton::new("tmux-submit-button", &ui)
        .variant(if text.is_none() {
            NcButtonVariant::Destructive
        } else {
            NcButtonVariant::Default
        })
        .label(m.text(confirm))
        .disabled(disabled)
        .loading(busy)
        .on_click(move |_, w, cx| dispatch(SidePanelAction::SystemTmuxSubmit, w, cx));
    let dialog = NcDialog::new("sp-tmux-prompt", m.text(title), &ui)
        .width(if create { 560. } else { 420. })
        .on_close(move |_, w, cx| {
            if !busy {
                close(SidePanelAction::SystemTmuxCancel, w, cx)
            }
        })
        .child(content)
        .footer(
            div()
                .flex()
                .justify_end()
                .gap(px(8.))
                .child(
                    div()
                        .debug_selector(|| "sp-tmux-cancel".into())
                        .child(cancel_btn),
                )
                .child(
                    div()
                        .debug_selector(|| "sp-tmux-submit".into())
                        .child(submit),
                ),
        );
    Some(
        if let Some(key) = description {
            dialog.description(m.format(key, &[("name", target)]))
        } else {
            dialog
        }
        .into_any_element(),
    )
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::*;
    use crate::chrome::side_panel::state::{TmuxDetails, TmuxSessionRow};
    use gpui_kit::test::TestWindowExt;

    struct Sample(SystemManagerPanelState);
    impl Render for Sample {
        fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let tokens =
                crate::theme::AppearanceStore::new(crate::theme::ResolvedThemeMode::Dark).tokens();
            let panel = cx.weak_entity();
            render_system_manager_panel(
                &tokens,
                &self.0,
                350.,
                std::rc::Rc::new(move |action, _, cx| {
                    if let SidePanelAction::SystemTmuxSnippetMode(mode) = action {
                        let _ = panel.update(cx, |sample, cx| {
                            sample.0.tmux_snippet_mode = mode;
                            cx.notify();
                        });
                    }
                }),
                w,
                cx,
            )
        }
    }

    #[::core::prelude::v1::test]
    fn native_tmux_loading_empty_and_failure_are_distinct_rows() {
        let mut scheduler = test_scheduler::TestSchedulerConfig::with_seed(0);
        scheduler.randomize_order = false;
        let scheduler = std::sync::Arc::new(test_scheduler::TestScheduler::new(scheduler));
        let mut app = TestAppContext::build(TestDispatcher::from_scheduler(scheduler), None);
        let (handle, panel) = app.update(|cx| {
            gpui_kit::init(cx);
            let row = TmuxSessionRow {
                name: "example".into(),
                windows: 0,
                attached: false,
                created: "1".into(),
                activity: String::new(),
            };
            let mut state = SystemManagerPanelState::default();
            state.active_tab = SystemManagerTab::Tmux;
            state.loaded = true;
            state.tmux_sessions.push(row.clone());
            state.expanded_tmux.insert(row.name.clone());
            state.tmux_details.insert(
                row.name.clone(),
                TmuxDetails {
                    summary: row,
                    request: uuid::Uuid::nil(),
                    loading: true,
                    updated: None,
                    reload: false,
                    windows: vec![],
                    clients: vec![],
                    error: None,
                },
            );
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|_| Sample(state))
            })
            .unwrap()
        });
        let mut ui = VisualTestContext::from_window(handle, &app);
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("sp-tmux-loading-example").is_some());
        assert!(ui.debug_bounds("sp-tmux-empty-example").is_none());
        ui.update(|w, cx| {
            panel.update(cx, |p, cx| {
                p.0.tmux_details.get_mut("example").unwrap().loading = false;
                cx.notify();
            });
            w.render_frame(cx);
        });
        assert!(ui.debug_bounds("sp-tmux-empty-example").is_some());
        ui.update(|w, cx| {
            panel.update(cx, |p, cx| {
                p.0.tmux_details.get_mut("example").unwrap().error =
                    Some("Fixture query failed".into());
                cx.notify();
            });
            w.render_frame(cx);
        });
        assert!(ui.debug_bounds("sp-tmux-error-example").is_some());
        assert!(ui.debug_bounds("sp-tmux-empty-example").is_none());
        ui.update(|w, cx| {
            panel.update(cx, |p, cx| {
                p.0.source_attempt = Some(uuid::Uuid::new_v4());
                p.0.tmux_prompt = Some(TmuxPrompt::NewSession);
                cx.notify();
            });
            w.render_frame(cx);
        });
        let button = ui.debug_bounds("sp-tmux-snippets").unwrap();
        ui.simulate_click(button.center(), Modifiers::default());
        ui.run_until_parked();
        ui.update(|w, cx| {
            w.render_frame(cx);
            assert!(panel.read(cx).0.tmux_snippet_mode);
            for (stroke, expected) in [("home", false), ("left", true), ("right", false), ("pagedown", true)] {
                w.press(stroke, cx);
                w.render_frame(cx);
                assert_eq!(panel.read(cx).0.tmux_snippet_mode, expected, "{stroke}");
            }
        });
    }
}
