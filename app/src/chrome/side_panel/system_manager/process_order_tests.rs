use super::*;

#[cfg(test)]
mod process_order_tests {
    use super::compare_processes;
    use crate::chrome::side_panel::state::{
        ProcessRow, ProcessSortField, SidePanelAction, SidePanelState, StableProcessOrder,
    };

    fn row(pid: u32, name: &str, user: &str, cpu: f32, mem: f32) -> ProcessRow {
        ProcessRow {
            pid,
            ppid: 1,
            user: user.to_string(),
            name: name.to_string(),
            cpu_pct: cpu,
            mem_pct: mem,
            mem_mb: 0,
            rss_kb: 0,
            vsz_kb: 0,
            elapsed: String::new(),
            state: "S".to_string(),
        }
    }

    fn pids(rows: &[&ProcessRow]) -> Vec<u32> {
        rows.iter().map(|row| row.pid).collect()
    }

    fn sorted<'a>(
        rows: &mut Vec<&'a ProcessRow>,
        sort: ProcessSortField,
        asc: bool,
    ) -> Vec<u32> {
        rows.sort_by(|a, b| compare_processes(a, b, sort, asc));
        pids(rows)
    }

    #[test]
    fn numeric_keys_sort_in_both_directions_with_pid_tiebreak() {
        let a = row(10, "a", "u", 5.0, 1.0);
        let b = row(20, "b", "u", 5.0, 3.0);
        let c = row(30, "c", "u", 1.0, 2.0);
        let mut rows: Vec<&ProcessRow> = vec![&a, &b, &c];

        assert_eq!(sorted(&mut rows, ProcessSortField::Cpu, false), vec![10, 20, 30]);
        assert_eq!(sorted(&mut rows, ProcessSortField::Cpu, true), vec![30, 10, 20]);
        assert_eq!(sorted(&mut rows, ProcessSortField::Mem, false), vec![20, 30, 10]);
        assert_eq!(sorted(&mut rows, ProcessSortField::Mem, true), vec![10, 30, 20]);
        assert_eq!(sorted(&mut rows, ProcessSortField::Pid, false), vec![30, 20, 10]);
        assert_eq!(sorted(&mut rows, ProcessSortField::Pid, true), vec![10, 20, 30]);
    }

    #[test]
    fn text_keys_use_icu_collation_instead_of_ascii() {
        let a = row(1, "apple", "root", 0.0, 0.0);
        let b = row(2, "Banana", "alice", 0.0, 0.0);
        let c = row(3, "cherry", "Bob", 0.0, 0.0);
        let mut rows: Vec<&ProcessRow> = vec![&a, &b, &c];

        // ASCII order would put "Banana" and "Bob" first.
        assert_eq!(sorted(&mut rows, ProcessSortField::Command, true), vec![1, 2, 3]);
        assert_eq!(sorted(&mut rows, ProcessSortField::Command, false), vec![3, 2, 1]);
        assert_eq!(sorted(&mut rows, ProcessSortField::User, true), vec![2, 3, 1]);
        assert_eq!(sorted(&mut rows, ProcessSortField::User, false), vec![1, 3, 2]);
    }

    #[test]
    fn command_order_matches_the_punctuation_order_electron_reported() {
        // Electron ordered these real `ps -eo args=` values with localeCompare as
        // "-bash" < "./node_modules/electron/dist/electron --" < "(sd-pam)" < "[cpuhp/0]";
        // ASCII order would put "(sd-pam)" first and "[cpuhp/0]" last.
        let rows = [
            row(1, "[cpuhp/0]", "root", 0.0, 0.0),
            row(2, "(sd-pam)", "root", 0.0, 0.0),
            row(3, "./node_modules/electron/dist/electron --", "root", 0.0, 0.0),
            row(4, "-bash", "root", 0.0, 0.0),
        ];
        let mut list: Vec<&ProcessRow> = rows.iter().collect();
        assert_eq!(sorted(&mut list, ProcessSortField::Command, true), vec![4, 3, 2, 1]);
        assert_eq!(sorted(&mut list, ProcessSortField::Command, false), vec![1, 2, 3, 4]);
    }

    #[test]
    fn nan_metrics_compare_equal_and_fall_back_to_pid() {
        let a = row(5, "a", "u", f32::NAN, f32::NAN);
        let b = row(3, "b", "u", f32::NAN, f32::NAN);
        let c = row(9, "c", "u", 1.0, 1.0);
        let mut rows: Vec<&ProcessRow> = vec![&a, &b, &c];

        assert_eq!(sorted(&mut rows, ProcessSortField::Cpu, true), vec![3, 5, 9]);
        assert_eq!(sorted(&mut rows, ProcessSortField::Cpu, false), vec![3, 5, 9]);
        assert_eq!(sorted(&mut rows, ProcessSortField::Mem, true), vec![3, 5, 9]);
        assert_eq!(sorted(&mut rows, ProcessSortField::Mem, false), vec![3, 5, 9]);
    }

    #[test]
    fn process_order_survives_the_render_snapshot_until_the_session_changes() {
        let mut state = SidePanelState::default();
        let first = row(11, "first", "u", 50., 0.);
        let second = row(22, "second", "u", 25., 0.);
        let sample = |hot: &ProcessRow| {
            let mut rows = vec![hot, &second];
            state.system.clone().process_order.borrow_mut().apply(
                &mut rows, "cpu", |a,b| compare_processes(a,b,ProcessSortField::Cpu,false)
            );
            pids(&rows)
        };
        assert_eq!(sample(&first), vec![11, 22]);
        let idle = row(11, "first", "u", 0., 0.);
        assert_eq!(sample(&idle), vec![11, 22]);
        state.system.process_order = Default::default();
        let mut rows = vec![&idle, &second];
        state.system.clone().process_order.borrow_mut().apply(
            &mut rows, "cpu", |a,b| compare_processes(a,b,ProcessSortField::Cpu,false)
        );
        assert_eq!(pids(&rows), vec![22, 11]);
    }

    #[test]
    fn order_is_kept_until_token_or_membership_changes() {
        let mut order = StableProcessOrder::default();
        let a = row(1, "a", "u", 1.0, 1.0);
        let b = row(2, "b", "u", 2.0, 2.0);
        let c = row(3, "c", "u", 3.0, 3.0);
        let mut rows: Vec<&ProcessRow> = vec![&a, &b, &c];
        let cpu_desc = |x: &ProcessRow, y: &ProcessRow| {
            compare_processes(x, y, ProcessSortField::Cpu, false)
        };
        order.apply(&mut rows, "Cpu|false|All|", cpu_desc);
        assert_eq!(pids(&rows), vec![3, 2, 1]);

        // Same pids and token, but the busiest process went idle: the order must not move.
        let c_idle = row(3, "c", "u", 0.0, 0.0);
        let mut rows: Vec<&ProcessRow> = vec![&a, &b, &c_idle];
        order.apply(&mut rows, "Cpu|false|All|", cpu_desc);
        assert_eq!(pids(&rows), vec![3, 2, 1]);

        // A membership change (pid 2 exited) re-sorts even though the token is unchanged:
        // the kept order would still start with pid 3, the re-sorted one starts with pid 1.
        let mut rows: Vec<&ProcessRow> = vec![&a, &c_idle];
        order.apply(&mut rows, "Cpu|false|All|", cpu_desc);
        assert_eq!(pids(&rows), vec![1, 3]);

        // A new sort token re-sorts as well.
        let mut rows: Vec<&ProcessRow> = vec![&a, &b, &c_idle];
        order.apply(&mut rows, "Cpu|true|All|", |x, y| {
            compare_processes(x, y, ProcessSortField::Cpu, true)
        });
        assert_eq!(pids(&rows), vec![3, 1, 2]);
    }

    #[test]
    fn tab_switch_resets_list_feedback_but_preserves_process_actions_and_selection() {
        use super::SystemManagerTab::{Ports, Processes, Services};
        let mut state = SidePanelState::new();
        state.apply(SidePanelAction::SystemSelectTab(Processes));
        state.apply(SidePanelAction::SystemSelectProcess(42));
        state.system.action_error = Some("signal failed".into());
        state.system.processes_error = Some("processes timed out".into());
        state.system.list_refreshing = true;
        state.apply(SidePanelAction::SystemSelectTab(Processes));
        assert!(state.system.list_refreshing);
        state.apply(SidePanelAction::SystemSelectTab(Ports));
        assert!(!state.system.list_refreshing);
        assert!(state.system.processes_error.is_none());
        assert!(state.system.action_error.is_none());
        state.system.action_error = Some("terminate failed".into());
        state.system.ports_error = Some("ports timed out".into());
        state.apply(SidePanelAction::SystemSelectTab(Services));
        assert!(state.system.action_error.is_none());
        assert!(state.system.ports_error.is_none());
        state.system.action_error = Some("stop failed".into());
        state.system.services_error = Some("services timed out".into());
        state.apply(SidePanelAction::SystemSelectTab(Processes));
        assert!(state.system.services_error.is_none());
        assert_eq!(state.system.action_error.as_deref(), Some("signal failed"));
        assert_eq!(state.system.selected_pid, Some(42));
        state.apply(SidePanelAction::SystemRefresh);
        state.apply(SidePanelAction::SystemSignalProcess { pid: 42, signal: "TERM" });
        state.apply(SidePanelAction::SystemConfirmCancel);
        state.apply(SidePanelAction::SystemOpenRenicePrompt(42));
        state.apply(SidePanelAction::SystemReniceCancel);
        assert_eq!(state.system.action_error.as_deref(), Some("signal failed"));
    }

    #[test]
    fn cycle_sort_defaults_match_electron() {
        let mut state = SidePanelState::new();
        assert_eq!(state.system.process_sort, ProcessSortField::Cpu);
        assert!(!state.system.process_sort_asc);

        // Clicking the active key toggles the direction.
        state.apply(SidePanelAction::SystemSetProcessSort(ProcessSortField::Cpu));
        assert!(state.system.process_sort_asc);

        // A new key starts in Electron's default direction.
        for (field, asc) in [
            (ProcessSortField::Mem, false),
            (ProcessSortField::Pid, false),
            (ProcessSortField::Command, true),
            (ProcessSortField::User, true),
        ] {
            state.apply(SidePanelAction::SystemSetProcessSort(field));
            assert_eq!(state.system.process_sort, field);
            assert_eq!(state.system.process_sort_asc, asc, "{field:?}");
        }

        state.apply(SidePanelAction::SystemSetProcessSort(ProcessSortField::User));
        assert!(!state.system.process_sort_asc);
    }
}
