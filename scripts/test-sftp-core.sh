#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
# Accept the old app module paths as well as the shorter library filters.
set -- "${@#chrome::sftp::}"
for filter in "$@"; do
    if [[ -z $filter ]]; then
        echo 'Empty SFTP core filter. Omit all arguments to run the full suite.' >&2
        exit 2
    fi
done
result=$(cargo test --locked -p netcatty-sftp-core --lib -- "$@") || {
    printf '%s\n' "$result"
    exit 1
}
printf '%s\n' "$result"
if ! grep -Eq '^test result: ok\. [1-9][0-9]* passed;' <<<"$result"; then
    echo 'No SFTP core tests ran. Check the transfer_center or follow_cwd filter.' >&2
    exit 1
fi
