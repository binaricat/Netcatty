use super::*;

#[cfg(all(test, feature = "ui-tests"))]
#[::core::prelude::v1::test]
fn scripts_empty_library_search_and_session_runs_are_exclusive() {
    use crate::chrome::side_panel::state::{ScriptRunItem, ScriptSnippet};
    use gpui_kit::test::TestWindowExt;

    struct Panel(ScriptsPanelState);
    impl Render for Panel {
        fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            render_scripts_panel(&NetcattyTokens::midnight(), &self.0, std::rc::Rc::new(|_, _, _| {}), w, cx)
        }
    }
    let mut app = TestAppContext::single();
    app.update(|cx| gpui_kit::init(cx));
    let (panel, ui) = app.add_window_view(|_, _| Panel(ScriptsPanelState {
        search_expanded: true, search_query: "archive".into(), ..Default::default()
    }));
    ui.simulate_resize(size(px(420.), px(720.)));
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("sp-scripts-empty-library").is_some());
    assert!(ui.debug_bounds("sp-scripts-no-results").is_none());
    ui.update(|w, cx| {
        panel.update(cx, |panel, cx| {
            panel.0.packages.push("archive".into());
            panel.0.snippets.push(ScriptSnippet {
                id: "fixture".into(), name: "Été".into(), command: "Öffnen".into(),
                package_path: "archive".into(), is_script: true,
            });
            cx.notify();
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("sp-scripts-empty-library").is_none());
    assert!(ui.debug_bounds("sp-scripts-no-results").is_some());
    for query in [" été ", "öffnen"] {
        ui.update(|w, cx| {
            UiInputRegistry::set_value(SCRIPTS_SEARCH_KEY, query, w, cx);
            w.render_frame(cx);
        });
        assert!(ui.debug_bounds("script-row-fixture").is_some(), "{query}");
        assert!(ui.debug_bounds("sp-scripts-no-results").is_none());
    }
    ui.update(|w, cx| {
        panel.update(cx, |panel, cx| {
            panel.0.active_tab = ScriptsTab::Running;
            panel.0.focused_session_id = Some("other".into());
            panel.0.runs = [("done", ScriptRunStatus::Completed), ("live", ScriptRunStatus::Running)]
                .map(|(id, status)| ScriptRunItem {
                    id: id.into(), session_id: "fixture".into(), snippet_id: "fixture".into(),
                    name: id.into(), command: String::new(), status, started_at: 1000,
                    ended_at: (status == ScriptRunStatus::Completed).then_some(2000),
                    operations: 0, activity_label: String::new(), progress: None,
                    waiting_for: None, error: None, logs: vec![], elapsed: String::new(),
                    output_preview: String::new(),
                }).into();
            cx.notify();
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("sp-scripts-empty-runs").is_some());
    assert!(ui.debug_bounds("sp-script-logs-live").is_none());
    ui.update(|w, cx| {
        panel.update(cx, |panel, cx| {
            panel.0.focused_session_id = Some("fixture".into());
            cx.notify();
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("sp-scripts-empty-runs").is_none());
    assert!(ui.debug_bounds("sp-script-logs-live").unwrap().top()
        < ui.debug_bounds("sp-script-logs-done").unwrap().top());
}

#[cfg(test)]
mod count_tests {
    use super::{history_results, history_search_labels, PackageIndex, HistoryEntry, HistoryPanelState, HistoryScope, Messages, ScriptsPanelState};
    use crate::chrome::side_panel::state::ScriptSnippet;

    #[test]
    fn history_search_distinguishes_no_matches_from_an_empty_host_after_refresh() {
        for (locale, hint, no_match, empty) in [
            ("en", "Search history...", "No results found", "No command history found on this host."),
            ("zh-CN", "搜索历史命令...", "没有匹配结果", "该主机上未找到命令历史。"),
        ] {
            let labels = Messages::for_locale(locale);
            let mut state = HistoryPanelState {
                scope: HistoryScope::Host, supported: true, session: Some("lab".into()),
                search_query: "zzz".into(),
                entries: vec![HistoryEntry {
                    id: "1".into(), command: "pwd".into(), host_label: "lab".into(), timestamp: None,
                }],
                ..Default::default()
            };
            assert!(history_results(&state, &state.search_query, labels).0.is_empty());
            assert_eq!(history_search_labels(&state, labels), (hint, no_match));
            state.entries.clear();
            assert_eq!(history_search_labels(&state, labels), (hint, empty));
        }
    }

    #[test]
    fn history_search_keeps_the_current_scope_total() {
        let mut state = HistoryPanelState {
            scope: HistoryScope::Host,
            entries: ["pwd", "git log", "git status"].map(|command| HistoryEntry {
                id: command.into(), command: command.into(), host_label: "lab".into(), timestamp: None,
            }).into(),
            ..Default::default()
        };
        for (locale, expected) in [("en", "3 commands"), ("zh-CN", "3 条")] {
            let labels = Messages::for_locale(locale);
            for (query, visible) in [("", 3), ("git", 2), ("zzz", 0), ("", 3)] {
                let (rows, total) = history_results(&state, query, labels);
                assert_eq!(rows.len(), visible);
                assert_eq!(total.as_deref(), Some(expected));
            }
        }
        state.scope = HistoryScope::Global;
        let labels = Messages::for_locale("zh-CN");
        assert_eq!(history_results(&state, "", labels).1, None);
        state.global_entries.push(state.entries[0].clone());
        assert_eq!(history_results(&state, "zzz", labels).1.as_deref(), Some("1 条"));
    }

    #[test]
    fn package_totals_include_descendants_but_not_similar_names() {
        let state = ScriptsPanelState {
            snippets: ["ops", "ops/db", "ops/db/a", "ops2", ""].map(|path| ScriptSnippet {
                id: path.into(), name: path.into(), package_path: path.into(),
                command: "pwd".into(), is_script: path == "ops",
            }).into(),
            ..Default::default()
        };
        let packages = state.all_packages();
        let index = PackageIndex::new(&state, &packages);
        assert_eq!(index.children[""], ["ops", "ops2"]);
        assert_eq!(index.children["ops"], ["ops/db"]);
        assert_eq!(index.direct["ops/db"].len(), 1);
        for (path, count) in [("ops", 3), ("ops/db", 2), ("ops/db/a", 1), ("ops2", 1), ("empty", 0)] {
            assert_eq!(index.count_label(path, Messages::for_locale("en")), format!("{count} script(s)"));
            assert_eq!(index.count_label(path, Messages::for_locale("zh-CN")), format!("{count} 个脚本"));
        }
    }
}
