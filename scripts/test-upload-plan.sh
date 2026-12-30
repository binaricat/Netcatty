#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
result=$(cargo test --locked -p netcatty-upload-plan --lib -- "$@") || {
    printf '%s\n' "$result"
    exit 1
}
printf '%s\n' "$result"
if ! grep -Eq '^test result: ok\. [1-9][0-9]* passed;' <<<"$result"; then
    echo 'No upload-plan tests ran. Check the filter; use tests:: instead of upload::plan::tests::.' >&2
    exit 1
fi
