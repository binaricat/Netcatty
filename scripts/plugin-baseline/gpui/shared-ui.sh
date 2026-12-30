#!/usr/bin/env bash
# Installed third-party package exercises, no external services or user profile.
set -euo pipefail
cd "$(dirname "$0")/../../.."
binary="${1:-}"
if [[ -z "$binary" ]]; then
  binary=$(CARGO_NET_OFFLINE=true python3 -B scripts/dev-macos.py test --offline --print-test-binary | tail -1)
fi
[[ -x "$binary" ]] || { echo "Missing GPUI test binary" >&2; exit 1; }
[[ "$binary" = /* ]] || binary="$PWD/$binary"
mkdir -p target/plugin-baseline
out=$(mktemp -d "$PWD/target/plugin-baseline/shared-ui.XXXXXXXX")
echo "$out"
mkdir "$out/profile"
export HOME="$out/profile" CFFIXED_USER_HOME="$out/profile" TMPDIR="$out/profile"
export SEED=0 NETCATTY_PREFERENCES_CYCLES=100 NETCATTY_PLACEMENT_CYCLES=100 NETCATTY_PALETTE_CYCLES=100 NETCATTY_COMMAND_CYCLES=100 NETCATTY_TERMINAL_MENU_CYCLES=100
trap 'rm -rf "$out/profile"' EXIT
cd app
cases=(installed_host_menu_uses_clicked_host_and_rejects_stale_actions
       installed_terminal_menus_use_the_clicked_session
       installed_application_menu_dispatches_and_revokes)
if [[ "${NETCATTY_MENUS_ONLY:-0}" != 1 ]]; then
  cases+=(installed_preferences_edit_reset_reopen_and_revoke \
            installed_terminal_plugin_follows_sessions_and_releases_mounts \
            installed_plugin_opens_all_contribution_placements plugin_palette_search_and_open \
            installed_palette_command_invokes_original_handler_and_releases_panel \
            installed_plugin_keyboard_uses_current_context_and_protects_text_entry \
            plugin_view_sorting auth_url_safety_host_draft_diff_managed_guard_and_agent_targets)
fi
for name in "${cases[@]}"; do
  run=("$binary" --test-threads=1 --nocapture "$name")
  if [[ "$(uname -s)" == Darwin && ( "$name" == installed_* || "$name" == plugin_palette_search_and_open ) ]]; then
    run=(/usr/bin/leaks --atExit -- "${run[@]}")
  fi
  "${run[@]}" >"$out/$name.log" 2>&1 || { tail -30 "$out/$name.log"; exit 1; }
  grep -Fq 'test result: ok. 1 passed;' "$out/$name.log" || { echo "Missing test $name" >&2; exit 1; }
  if [[ "${run[0]}" == /usr/bin/leaks ]]; then
    grep -F '0 leaks for 0 total leaked bytes' "$out/$name.log"
  fi
  echo "Passed $name"
done
