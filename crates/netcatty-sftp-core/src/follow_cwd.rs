//! Pure state and decision helpers for keeping an SFTP pane aligned with a terminal.
//!
//! 1:1 Rust port of official Netcatty `domain/sftpFollowTerminalCwd.ts` +
//! `domain/sftpFollowTerminalCwd.test.ts`.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SftpFollowTerminalCwdBlock {
    pub connection_id: String,
    pub terminal_cwd: String,
}

#[derive(Debug, Clone, Copy)]
pub struct SftpFollowTerminalCwdContext<'a> {
    pub follow_enabled: bool,
    pub is_visible: bool,
    pub terminal_cwd: Option<&'a str>,
    pub current_path: Option<&'a str>,
    pub connection_id: Option<&'a str>,
    pub has_active_work: bool,
    pub is_connected: bool,
    /// Skip auto-follow while this terminal cwd cannot be reached on SFTP.
    pub blocked_follow: Option<&'a SftpFollowTerminalCwdBlock>,
    /// Skip auto-follow after this terminal cwd was already handled for the connection.
    pub handled_follow: Option<&'a SftpFollowTerminalCwdBlock>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SftpFollowTerminalCwdSyncResultContext<'a> {
    pub sync_generation: u64,
    pub current_generation: u64,
    pub follow_enabled: bool,
    pub can_follow: bool,
    /// `None` means guard not requested; `Some(None)` means expected absent origin.
    pub expected_session_id: Option<Option<&'a str>>,
    /// `None` means live origin omitted; `Some(None)` means live focused origin absent.
    pub live_session_id: Option<Option<&'a str>>,
    pub expected_connection_id: Option<Option<&'a str>>,
    pub live_connection_id: Option<Option<&'a str>>,
    pub pane_connection_id: Option<Option<&'a str>>,
    pub expected_terminal_cwd: Option<Option<&'a str>>,
    pub live_terminal_cwd: Option<&'a str>,
    pub require_live_terminal_cwd: bool,
}

/// Whether a change of the live `activeTerminalCwd` input must invalidate the
/// handled/blocked follow bookkeeping (`domain/sftpFollowTerminalCwd.ts:54-68`).
///
/// Hidden surfaces receive synthetic `None` and get the live value back when
/// visible again: ignore `None` while hidden, but invalidate on any concrete
/// cwd change or visible-to-`None` transition.
pub fn should_invalidate_follow_bookkeeping_on_cwd_change(
    next_cwd: Option<&str>,
    last_cwd: Option<&str>,
    is_visible: bool,
) -> bool {
    if next_cwd == last_cwd {
        return false;
    }
    if !is_visible {
        return next_cwd.is_some();
    }
    true
}

/// Whether the one-shot "first open" terminal cwd sync must re-arm
/// (`domain/sftpFollowTerminalCwd.ts:82-96`).
pub fn should_reset_initial_follow_terminal_cwd_sync(
    is_visible: bool,
    owner_panel_open: bool,
    connection_id: Option<&str>,
    tracked_connection_id: Option<&str>,
) -> bool {
    if connection_id != tracked_connection_id {
        return true;
    }
    !is_visible && !owner_panel_open
}

/// Whether a hide transition with the owning panel still open must latch the
/// pending first-open fresh-CWD probe as interrupted
/// (`domain/sftpFollowTerminalCwd.ts:112-118`).
pub fn should_latch_initial_follow_interruption(is_visible: bool, owner_panel_open: bool) -> bool {
    !is_visible && owner_panel_open
}

/// Whether an unfinished one-shot "first open" sync attempt may release its
/// consumed slot so a retry can re-arm (`domain/sftpFollowTerminalCwd.ts:132-138`).
pub fn should_release_initial_follow_sync_attempt(
    is_visible: bool,
    owner_panel_open: bool,
) -> bool {
    is_visible || !owner_panel_open
}

/// Tri-state host override (`hostFollow ?? globalFollow`)
/// (`domain/sftpFollowTerminalCwd.ts:140-143`).
pub fn resolve_host_follow_terminal_cwd(
    host_follow_terminal_cwd: Option<bool>,
    global_follow_terminal_cwd: bool,
) -> bool {
    host_follow_terminal_cwd.unwrap_or(global_follow_terminal_cwd)
}

/// Prefer the visible SFTP host over the fallback terminal host
/// (`domain/sftpFollowTerminalCwd.ts:145-148`).
pub fn resolve_sftp_follow_terminal_cwd_target_host<'a, T>(
    visible_host: Option<&'a T>,
    fallback_host: Option<&'a T>,
) -> Option<&'a T> {
    visible_host.or(fallback_host)
}

/// Clear a follow block once the active non-loading connection reaches `blocked_follow.terminal_cwd`
/// (`domain/sftpFollowTerminalCwd.ts:171-182`).
pub fn should_clear_blocked_follow_on_reach(
    blocked_follow: Option<&SftpFollowTerminalCwdBlock>,
    connection_id: Option<&str>,
    current_path: Option<&str>,
    loading: bool,
) -> bool {
    if loading {
        return false;
    }
    let (Some(blocked), Some(conn_id), Some(cur_path)) =
        (blocked_follow, connection_id, current_path)
    else {
        return false;
    };
    if conn_id.is_empty() || cur_path.is_empty() {
        return false;
    }
    blocked.connection_id == conn_id && blocked.terminal_cwd == cur_path
}

/// Whether an in-flight follow probe still belongs to the terminal that started it
/// (`domain/sftpFollowTerminalCwd.ts:189-199`).
pub fn is_follow_origin_still_current(
    expected_origin_id: Option<&str>,
    live_origin_id: Option<Option<&str>>,
) -> bool {
    let Some(live) = live_origin_id else {
        return true;
    };
    match expected_origin_id {
        None => live.is_none(),
        Some(expected) => live == Some(expected),
    }
}

/// Whether an async follow result still belongs to the current terminal/connection state
/// (`domain/sftpFollowTerminalCwd.ts:202-235`).
pub fn should_apply_follow_terminal_cwd_sync_result(
    ctx: &SftpFollowTerminalCwdSyncResultContext<'_>,
) -> bool {
    if ctx.sync_generation != ctx.current_generation || !ctx.follow_enabled || !ctx.can_follow {
        return false;
    }
    if let Some(expected_session) = ctx.expected_session_id {
        if !is_follow_origin_still_current(expected_session, ctx.live_session_id) {
            return false;
        }
    }
    if let Some(expected_conn_opt) = ctx.expected_connection_id {
        let Some(expected_conn) = expected_conn_opt.filter(|s| !s.is_empty()) else {
            return false;
        };
        if let Some(live_conn) = ctx.live_connection_id {
            if live_conn != Some(expected_conn) {
                return false;
            }
        }
        if let Some(pane_conn) = ctx.pane_connection_id {
            if pane_conn != Some(expected_conn) {
                return false;
            }
        }
    }
    if let Some(expected_cwd) = ctx.expected_terminal_cwd {
        let live_cwd = ctx.live_terminal_cwd.filter(|s| !s.is_empty());
        if ctx.require_live_terminal_cwd && live_cwd.is_none() {
            return false;
        }
        if let Some(live) = live_cwd {
            if expected_cwd != Some(live) {
                return false;
            }
        }
    }
    true
}

/// Whether SFTP should auto-navigate to match the linked terminal cwd
/// (`domain/sftpFollowTerminalCwd.ts:238-270`).
pub fn should_follow_terminal_cwd_navigate(ctx: &SftpFollowTerminalCwdContext<'_>) -> bool {
    if !ctx.follow_enabled || !ctx.is_visible || !ctx.is_connected {
        return false;
    }
    if ctx.has_active_work {
        return false;
    }
    let Some(terminal_cwd) = ctx.terminal_cwd.filter(|s| {
        // ECMAScript trim includes BOM but excludes NEXT LINE.
        !s.trim_matches(|c: char| c == '\u{feff}' || (c.is_whitespace() && c != '\u{85}')).is_empty()
    }) else {
        return false;
    };
    if let (Some(handled), Some(conn_id)) = (
        ctx.handled_follow,
        ctx.connection_id.filter(|s| !s.is_empty()),
    ) {
        if handled.connection_id == conn_id && handled.terminal_cwd == terminal_cwd {
            return false;
        }
    }
    if let (Some(blocked), Some(conn_id)) = (
        ctx.blocked_follow,
        ctx.connection_id.filter(|s| !s.is_empty()),
    ) {
        if blocked.connection_id == conn_id && blocked.terminal_cwd == terminal_cwd {
            return false;
        }
    }
    let Some(current_path) = ctx.current_path.filter(|s| !s.is_empty()) else {
        return false;
    };
    current_path != terminal_cwd
}

/// Fallback home path when switching to an untracked split sibling
/// (`domain/sftpFollowTerminalCwd.ts:276-289`).
pub fn fallback_follow_path_for_untracked_session(
    origin_changed: bool,
    home_dir: Option<&str>,
    current_path: Option<&str>,
) -> Option<String> {
    if !origin_changed {
        return None;
    }
    let home = home_dir.filter(|h| h.starts_with('/'))?;
    if current_path == Some(home) {
        return None;
    }
    Some(home.to_string())
}

/// Accept POSIX `/...`, Windows drive `C:\...` / `C:/...`, or UNC `\\server\share`
/// (`domain/sftpFollowTerminalCwd.ts:292-294`).
pub fn is_sftp_follow_target_path(path: &str) -> bool {
    if path.starts_with('/') {
        return true;
    }
    let bytes = path.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
    {
        return true;
    }
    if let Some(rest) = path.strip_prefix(r"\\") {
        if let Some((server, share)) = rest.split_once('\\') {
            return !server.is_empty() && !share.is_empty() && !share.starts_with('\\');
        }
    }
    false
}

/// Best-effort Unix home dir from an already-open SFTP path
/// (`domain/sftpFollowTerminalCwd.ts:296-301`).
pub fn guess_unix_home_dir_from_path(path: Option<&str>) -> Option<String> {
    let path = path.filter(|p| p.starts_with('/'))?;
    if path == "/root" || path.starts_with("/root/") {
        return Some("/root".to_string());
    }
    if let Some(rest) = path.strip_prefix("/home/") {
        let user = rest.split('/').next()?;
        if !user.is_empty() {
            return Some(format!("/home/{user}"));
        }
    }
    None
}

/// Expand prompt `~` / `~/...` so SFTP navigate does not turn it into `/~`
/// (`domain/sftpFollowTerminalCwd.ts:304-315`).
pub fn resolve_terminal_cwd_for_sftp(
    cwd: &str,
    home_dir: Option<&str>,
    current_path: Option<&str>,
) -> String {
    let home = home_dir
        .filter(|h| h.starts_with('/'))
        .map(str::to_string)
        .or_else(|| guess_unix_home_dir_from_path(current_path));
    if cwd == "~" {
        return home.unwrap_or_else(|| cwd.to_string());
    }
    if let (Some(rest), Some(home)) = (cwd.strip_prefix("~/"), home) {
        return format!("{}/{}", home.trim_end_matches('/'), rest);
    }
    cwd.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_ctx() -> SftpFollowTerminalCwdContext<'static> {
        SftpFollowTerminalCwdContext {
            follow_enabled: true,
            is_visible: true,
            terminal_cwd: Some("/home/user/project"),
            current_path: Some("/home/user"),
            connection_id: Some("conn-1"),
            has_active_work: false,
            is_connected: true,
            blocked_follow: None,
            handled_follow: None,
        }
    }

    #[test]
    fn follow_navigate_checks_flags_paths_blocked_and_handled_bookkeeping() {
        let base = base_ctx();
        assert!(should_follow_terminal_cwd_navigate(&base));
        assert!(!should_follow_terminal_cwd_navigate(&SftpFollowTerminalCwdContext {
            current_path: Some("/home/user/project"),
            ..base
        }));
        assert!(!should_follow_terminal_cwd_navigate(&SftpFollowTerminalCwdContext {
            follow_enabled: false,
            ..base
        }));
        assert!(!should_follow_terminal_cwd_navigate(&SftpFollowTerminalCwdContext {
            is_visible: false,
            ..base
        }));
        assert!(!should_follow_terminal_cwd_navigate(&SftpFollowTerminalCwdContext {
            is_connected: false,
            ..base
        }));
        assert!(!should_follow_terminal_cwd_navigate(&SftpFollowTerminalCwdContext {
            has_active_work: true,
            ..base
        }));
        assert!(!should_follow_terminal_cwd_navigate(&SftpFollowTerminalCwdContext {
            terminal_cwd: None,
            ..base
        }));
        assert!(!should_follow_terminal_cwd_navigate(&SftpFollowTerminalCwdContext {
            terminal_cwd: Some(" \u{feff} "),
            ..base
        }));

        let block = SftpFollowTerminalCwdBlock {
            connection_id: "conn-1".into(),
            terminal_cwd: "/home/user/project".into(),
        };
        assert!(!should_follow_terminal_cwd_navigate(&SftpFollowTerminalCwdContext {
            blocked_follow: Some(&block),
            ..base
        }));
        assert!(should_follow_terminal_cwd_navigate(&SftpFollowTerminalCwdContext {
            connection_id: Some("conn-2"),
            blocked_follow: Some(&block),
            ..base
        }));
        assert!(should_follow_terminal_cwd_navigate(&SftpFollowTerminalCwdContext {
            terminal_cwd: Some("/home/user/other"),
            blocked_follow: Some(&block),
            ..base
        }));

        // Manual navigation is not recaptured once handled for (connectionId, terminalCwd)
        assert!(!should_follow_terminal_cwd_navigate(&SftpFollowTerminalCwdContext {
            current_path: Some("/srv/bookmark"),
            handled_follow: Some(&block),
            ..base
        }));
        // Resumes once terminal cwd changes
        assert!(should_follow_terminal_cwd_navigate(&SftpFollowTerminalCwdContext {
            terminal_cwd: Some("/home/user/other"),
            current_path: Some("/srv/bookmark"),
            handled_follow: Some(&block),
            ..base
        }));
    }

    #[test]
    fn bookkeeping_invalidation_ignores_hidden_synthetic_null_and_invalidates_real_changes() {
        assert!(!should_invalidate_follow_bookkeeping_on_cwd_change(
            None,
            Some("/home/user/project"),
            false
        ));
        assert!(!should_invalidate_follow_bookkeeping_on_cwd_change(
            Some("/home/user/project"),
            Some("/home/user/project"),
            false
        ));
        assert!(!should_invalidate_follow_bookkeeping_on_cwd_change(
            Some("/home/user/project"),
            Some("/home/user/project"),
            true
        ));
        assert!(!should_invalidate_follow_bookkeeping_on_cwd_change(None, None, false));

        assert!(should_invalidate_follow_bookkeeping_on_cwd_change(
            Some("/home/user/other"),
            Some("/home/user/project"),
            true
        ));
        assert!(should_invalidate_follow_bookkeeping_on_cwd_change(
            Some("/home/user/other"),
            Some("/home/user/project"),
            false
        ));
        assert!(should_invalidate_follow_bookkeeping_on_cwd_change(
            Some("/home/user/other"),
            None,
            true
        ));
        assert!(should_invalidate_follow_bookkeeping_on_cwd_change(
            None,
            Some("/home/user/project"),
            true
        ));
    }

    #[test]
    fn sync_result_guards_generation_origin_connection_and_cwd_drift() {
        assert!(should_apply_follow_terminal_cwd_sync_result(
            &SftpFollowTerminalCwdSyncResultContext {
                sync_generation: 2,
                current_generation: 2,
                follow_enabled: true,
                can_follow: true,
                ..Default::default()
            }
        ));
        assert!(!should_apply_follow_terminal_cwd_sync_result(
            &SftpFollowTerminalCwdSyncResultContext {
                sync_generation: 1,
                current_generation: 2,
                follow_enabled: true,
                can_follow: true,
                ..Default::default()
            }
        ));
        assert!(!should_apply_follow_terminal_cwd_sync_result(
            &SftpFollowTerminalCwdSyncResultContext {
                sync_generation: 2,
                current_generation: 2,
                follow_enabled: false,
                can_follow: true,
                ..Default::default()
            }
        ));
        assert!(!should_apply_follow_terminal_cwd_sync_result(
            &SftpFollowTerminalCwdSyncResultContext {
                sync_generation: 2,
                current_generation: 2,
                follow_enabled: true,
                can_follow: false,
                ..Default::default()
            }
        ));
        // Null origin rejects later focus appearance
        assert!(should_apply_follow_terminal_cwd_sync_result(
            &SftpFollowTerminalCwdSyncResultContext {
                sync_generation: 2,
                current_generation: 2,
                follow_enabled: true,
                can_follow: true,
                expected_session_id: Some(None),
                live_session_id: Some(None),
                ..Default::default()
            }
        ));
        assert!(!should_apply_follow_terminal_cwd_sync_result(
            &SftpFollowTerminalCwdSyncResultContext {
                sync_generation: 2,
                current_generation: 2,
                follow_enabled: true,
                can_follow: true,
                expected_session_id: Some(None),
                live_session_id: Some(Some("mosh-b")),
                ..Default::default()
            }
        ));
        // Session switch rejected
        assert!(!should_apply_follow_terminal_cwd_sync_result(
            &SftpFollowTerminalCwdSyncResultContext {
                sync_generation: 2,
                current_generation: 2,
                follow_enabled: true,
                can_follow: true,
                expected_session_id: Some(Some("session-a")),
                live_session_id: Some(Some("session-b")),
                ..Default::default()
            }
        ));
        // Connection switch rejected
        assert!(!should_apply_follow_terminal_cwd_sync_result(
            &SftpFollowTerminalCwdSyncResultContext {
                sync_generation: 2,
                current_generation: 2,
                follow_enabled: true,
                can_follow: true,
                expected_connection_id: Some(Some("conn-1")),
                live_connection_id: Some(Some("conn-2")),
                pane_connection_id: Some(Some("conn-2")),
                ..Default::default()
            }
        ));
        // Drifted cwd rejected
        assert!(!should_apply_follow_terminal_cwd_sync_result(
            &SftpFollowTerminalCwdSyncResultContext {
                sync_generation: 2,
                current_generation: 2,
                follow_enabled: true,
                can_follow: true,
                expected_connection_id: Some(Some("conn-1")),
                live_connection_id: Some(Some("conn-1")),
                pane_connection_id: Some(Some("conn-1")),
                expected_terminal_cwd: Some(Some("/srv/old")),
                live_terminal_cwd: Some("/srv/new"),
                ..Default::default()
            }
        ));
        // Missing live cwd rejected iff require_live_terminal_cwd
        assert!(!should_apply_follow_terminal_cwd_sync_result(
            &SftpFollowTerminalCwdSyncResultContext {
                sync_generation: 2,
                current_generation: 2,
                follow_enabled: true,
                can_follow: true,
                expected_connection_id: Some(Some("conn-1")),
                live_connection_id: Some(Some("conn-1")),
                pane_connection_id: Some(Some("conn-1")),
                expected_terminal_cwd: Some(Some("/srv/project")),
                live_terminal_cwd: None,
                require_live_terminal_cwd: true,
                ..Default::default()
            }
        ));
        assert!(should_apply_follow_terminal_cwd_sync_result(
            &SftpFollowTerminalCwdSyncResultContext {
                sync_generation: 2,
                current_generation: 2,
                follow_enabled: true,
                can_follow: true,
                expected_connection_id: Some(Some("conn-1")),
                live_connection_id: Some(Some("conn-1")),
                pane_connection_id: Some(Some("conn-1")),
                expected_terminal_cwd: Some(Some("/srv/project")),
                live_terminal_cwd: None,
                require_live_terminal_cwd: false,
                ..Default::default()
            }
        ));
    }

    #[test]
    fn initial_sync_lifecycle_and_tilde_expansion_match_official_spec() {
        assert!(should_reset_initial_follow_terminal_cwd_sync(
            true,
            true,
            Some("conn-2"),
            Some("conn-1")
        ));
        assert!(should_reset_initial_follow_terminal_cwd_sync(
            false,
            false,
            Some("conn-1"),
            Some("conn-1")
        ));
        assert!(!should_reset_initial_follow_terminal_cwd_sync(
            false,
            true,
            Some("conn-1"),
            Some("conn-1")
        ));
        assert!(should_latch_initial_follow_interruption(false, true));
        assert!(!should_latch_initial_follow_interruption(true, true));
        assert!(!should_latch_initial_follow_interruption(false, false));
        assert!(!should_release_initial_follow_sync_attempt(false, true));
        assert!(should_release_initial_follow_sync_attempt(true, true));
        assert!(should_release_initial_follow_sync_attempt(false, false));

        assert!(resolve_host_follow_terminal_cwd(None, true));
        assert!(!resolve_host_follow_terminal_cwd(None, false));
        assert!(resolve_host_follow_terminal_cwd(Some(true), false));
        assert!(!resolve_host_follow_terminal_cwd(Some(false), true));

        let block = SftpFollowTerminalCwdBlock {
            connection_id: "conn-1".into(),
            terminal_cwd: "/home/user/project".into(),
        };
        assert!(should_clear_blocked_follow_on_reach(
            Some(&block),
            Some("conn-1"),
            Some("/home/user/project"),
            false
        ));
        assert!(!should_clear_blocked_follow_on_reach(
            Some(&block),
            Some("conn-1"),
            Some("/home/user/project"),
            true
        ));

        assert_eq!(resolve_terminal_cwd_for_sftp("~", Some("/root"), None), "/root");
        assert_eq!(
            resolve_terminal_cwd_for_sftp("~/codes", Some("/root/"), None),
            "/root/codes"
        );
        assert_eq!(
            resolve_terminal_cwd_for_sftp("/var/log", Some("/root"), None),
            "/var/log"
        );
        assert_eq!(
            resolve_terminal_cwd_for_sftp("~", None, Some("/root/projects")),
            "/root"
        );
        assert_eq!(resolve_terminal_cwd_for_sftp("~", None, None), "~");

        assert_eq!(
            fallback_follow_path_for_untracked_session(
                true,
                Some("/root"),
                Some("/data/app/doris")
            )
            .as_deref(),
            Some("/root")
        );
        assert_eq!(
            fallback_follow_path_for_untracked_session(
                false,
                Some("/root"),
                Some("/data/app/doris")
            ),
            None
        );
        assert_eq!(
            fallback_follow_path_for_untracked_session(true, Some("/root"), Some("/root")),
            None
        );
        assert!(is_sftp_follow_target_path("/srv/app"));
        assert!(is_sftp_follow_target_path(r"C:\Users\ops"));
        assert!(is_sftp_follow_target_path(r"\\server\share"));
        assert!(!is_sftp_follow_target_path("relative/dir"));
    }
}
