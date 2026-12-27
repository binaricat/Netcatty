#!/usr/bin/env bash
# Fixed pre-commit step: fail when conflict markers are left in the tree or the index.
# Usage: scripts/check-conflict-markers.sh [--cached]
set -euo pipefail

root=$(git rev-parse --show-toplevel)
cd "$root"

if (( $# > 1 )) || [[ $# == 1 && $1 != --cached ]]; then
  echo "Usage: $0 [--cached]" >&2
  exit 2
fi

check_markers() {
  local status
  if git grep -nI "$1" -E '^(<<<<<<<|>>>>>>>)' -- .; then
    echo "check-conflict-markers: conflict markers found ($1), not committing" >&2
    exit 1
  else
    status=$?
  fi
  if (( status != 1 )); then
    echo "check-conflict-markers: git grep $1 failed ($status)" >&2
    exit "$status"
  fi
}

check_markers --cached
if (( $# == 0 )); then
  check_markers --untracked
fi

echo "check-conflict-markers: clean"
