#!/usr/bin/env bash
set -euo pipefail

# Stand in for Cargo so even invalid filters must fail before a build starts.
cargo() {
    [[ $* == 'test --locked -p netcatty-sftp-core --lib --'* ]] || return 1
    shift 6
    local count=0
    if (( $# == 0 )); then
        count=19
    elif [[ $# == 1 && $1 == follow_cwd::tests:: ]]; then
        count=4
    elif [[ $# != 1 || $1 != nonexistent_filter ]]; then
        return 1
    fi
    printf 'test result: ok. %d passed;\n' "$count"
}
export -f cargo

check() {
    local expected=$1 passed=$2 status=0 output
    shift 2
    output=$(bash "$(dirname "$0")/test-sftp-core.sh" "$@" 2>&1) || status=$?
    if [[ $status != "$expected" || $output != *"$passed"* ]]; then
        printf 'Expected %s (%s), got %s: %s\n' "$expected" "$passed" "$status" "$output" >&2
        exit 1
    fi
}

check 2 'Empty SFTP' ''
check 2 'Empty SFTP' chrome::sftp::
check 2 'Empty SFTP' follow_cwd::tests:: ''
check 2 'Empty SFTP' chrome::sftp:: follow_cwd::tests::
check 0 '19 passed;'
check 0 '4 passed;' chrome::sftp::follow_cwd::tests::
check 1 '0 passed;' nonexistent_filter
