"""Check saved, per-package libtest --list output without invoking Cargo.

Use regression.py --offline --only PACKAGE --list for each core and the
ui-tests app binary's --list for --app. Do not use the combined inventory.
Use the transport library's --list for --transport (remote_desktop::tests::
is sufficient). Use the same platform and feature set for all inventories.
Optionally supply --domain (session_log::format::) and/or --settings
(cloud_preferences::) to check those rules and their retained app tests.
The six required lists check 16 names. Add --domain for 13 more and
--settings for 4 more (33 together). On Unix, add --unix-logs with
--domain for 2 more (35 total). Independently add --vault for two rename
rules and two app callers (39 with all options). This checks ownership only, not whether
the tests ran or all lists came from the same revision.
"""
import argparse
from collections import Counter
from pathlib import Path
import sys


HISTORY = 'chrome::side_panel::ai_chat::history_search::tests::'
EXPECTED = {
    'editor': (
        'save_coordinator::tests::save_coordinator_keeps_distinct_requested_revisions_in_order',
        'save_coordinator::tests::save_coordinator_serializes_queues_followup_and_drops_stale_reset',
    ),
    'rdp': (
        'pointer::tests::map_viewport_to_framebuffer_covers_all_four_scaling_modes',
        'pointer::tests::scaling_mode_preserves_wire_names_and_default',
    ),
    'transport': (
        'remote_desktop::tests::direct_rdp_connection_can_run_outside_a_tokio_runtime',
    ),
    'sftp': (
        'bytes::tests::transfer_bytes_match_the_electron_formatter',
        'bytes::tests::tree_node_bytes_match_the_electron_formatter',
        'follow_cwd::tests::sync_result_guards_generation_origin_connection_and_cwd_drift',
        'transfer_center::tests::browse_session_tracks_worker_and_retryable_history_separately',
    ),
    'catty-read': (
        'history_search::tests::search_budget_keeps_latest_messages_and_skips_oversized_tails',
        'history_search::tests::search_sees_visible_fields_old_file_labels_and_title_readings_only',
    ),
    'app': (
        'chrome::editor::tests::promotion_snapshot_uses_latest_saved_baseline_and_blocks_while_saving',
        'runtime::rdp_vnc_runtime::recording::tests::recording_caps_hidpi_and_letterboxes_resized_frames',
        'chrome::sftp::connected_hosts::tests::filters_non_reusable_and_sftp_owned_sessions',
        HISTORY + 'cache_keeps_recent_chats_and_replaces_a_changed_snapshot',
        HISTORY + 'changing_one_chat_does_not_restart_the_entire_history_scan',
    ),
}


LOG_RUNTIME = 'runtime::terminal_runtime::session_log::tests::'
LOG_SETTINGS = 'runtime::settings_runtime::session_logs::tests::'
CLOUD = 'runtime::settings_runtime::cloud_preferences::tests::'
OPTIONAL = {
    'vault': (
        'tests::group_rename_checks_full_sibling_paths_except_self',
        'tests::group_rename_rejects_empty_segments_and_separators',
    ),
    'domain': (
        'session_log::format::tests::legacy_labels_and_storage_keys_are_not_file_extensions',
        'session_log::format::tests::only_an_existing_appended_path_needs_another_confirmation',
    ),
    'settings': (
        'cloud_preferences::tests::invalid_legacy_values_keep_local_overrides_and_valid_siblings',
        'cloud_preferences::tests::projection_maps_native_css_and_excludes_device_fields',
    ),
}
RETAINED = {
    'vault': (
        'chrome::vault::tests::vault_header_wraps_and_group_dialogs_validate_paths',
        'shell::vault_names::tests::inline_host_and_group_names_commit_cancel_and_keep_descendants',
    ),
    'domain': (
        LOG_SETTINGS + 'independent_settings_windows_update_only_the_changed_key_on_disk',
        LOG_SETTINGS + 'stored_labels_and_invalid_values_preserve_their_original_meanings',
        LOG_RUNTIME + 'an_old_attempt_cannot_start_stop_or_overwrite_a_reconnected_session',
        LOG_RUNTIME + 'automatic_start_stops_a_running_manual_recording_and_keeps_its_bytes',
        LOG_RUNTIME + 'manual_file_follows_reconnect_without_automatic_recording',
        LOG_RUNTIME + 'manual_start_is_refused_while_automatic_recording_runs',
        LOG_RUNTIME + 'same_decoded_text_reaches_the_grid_and_file_before_close_flush',
        'runtime::terminal_runtime::tests::telnet_echo_mode_updates_adapter_local_echo_and_session_log',
        'shell::session_log_auto_tests::automatic_log_stays_off_when_session_logs_are_disabled',
        'shell::session_log_auto_tests::automatic_raw_log_records_local_pty_output_byte_for_byte',
        'shell::session_log_auto_tests::automatic_text_log_renders_local_pty_output_as_plain_text',
    ),
    'settings': (
        CLOUD + 'reconciles_partial_wire_settings_and_survives_restart_and_local_overrides',
        CLOUD + 'selects_portable_preferences_from_old_native_profiles_and_tracks_resets',
    ),
}
UNIX_LOGS = (
    'shell::session_log_actions::manual_log_extension_collision_requires_overwrite_confirmation',
    'shell::ssh_reconnect::tests::native_local_exit_records_each_attempt_and_click_only_focuses_until_enter',
)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for package in (*EXPECTED, *OPTIONAL):
        parser.add_argument('--' + package, dest=package, required=package in EXPECTED,
                            type=Path, default=argparse.SUPPRESS)
    parser.add_argument('--unix-logs', action='store_true',
                        help='require the two Unix-only app tests with --domain')
    paths = vars(parser.parse_args())
    unix_logs = paths.pop('unix_logs')
    if unix_logs and 'domain' not in paths:
        parser.error('--unix-logs requires --domain')
    owners = {name: pkg for pkg, names in EXPECTED.items() for name in names}
    for package in OPTIONAL.keys() & paths.keys():
        owners.update(dict.fromkeys(OPTIONAL[package], package))
        owners.update(dict.fromkeys(RETAINED[package], 'app'))
    if unix_logs:
        owners.update(dict.fromkeys(UNIX_LOGS, 'app'))
    # Match the leaf only to flag a stale module path, never to satisfy a check.
    leaves = {name.rsplit('::', 1)[-1]: name for name in owners}
    found = Counter()
    errors = []
    for package, path in paths.items():
        try:
            lines = path.read_text(encoding='utf-8-sig').splitlines()
        except (OSError, UnicodeError) as exc:
            parser.error(f'{package}: {exc}')
        tests = [line.removesuffix(': test') for line in lines if line.endswith(': test')]
        if not tests:
            errors.append(f'{package}: zero tests in {path}')
        for test in tests:
            expected = leaves.get(test.rsplit('::', 1)[-1])
            if not expected:
                continue
            if owners[expected] != package or expected != test:
                errors.append(f'wrong package/path: {package} {test}; expected {owners[expected]} {expected}')
            else:
                found[test] += 1
    for name, package in owners.items():
        if found[name] != 1:
            reason = 'missing' if not found[name] else 'duplicate'
            errors.append(f'{reason}: {package} {name} ({found[name]} matches)')
    if errors:
        sys.exit('\n'.join(errors))
    print(f'Checked {len(owners)} representative test names and package assignments (list only).')


if __name__ == '__main__':
    main()
