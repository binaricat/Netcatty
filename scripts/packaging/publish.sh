#!/usr/bin/env bash
set -euo pipefail
tag=${GITHUB_REF_NAME:?}
repo=${GITHUB_REPOSITORY:?}
[[ "$repo" == binaricat/Netcatty && "$GITHUB_REF" == "refs/tags/$tag" ]]
check_tag() {
  [[ "$(gh api "repos/$repo/commits/$tag" --jq .sha)" == "$GITHUB_SHA" ]]
  [[ "$(gh api "repos/$repo/commits/main" --jq .sha)" == "$GITHUB_SHA" ]]
}
check_tag
(cd release && sha256sum -c SHA256SUMS)
# Do not edit an existing public release. A partial upload stays private.
gh release create "$tag" --draft --verify-tag --title "Netcatty $tag" --notes-file release_notes.md
gh release upload "$tag" release/*
id=$(gh release view "$tag" --json databaseId,isDraft --jq 'select(.isDraft) | .databaseId')
test -n "$id"
gh api "repos/$repo/releases/$id/assets?per_page=100" | python3 scripts/packaging/release.py --verify-upload
check_tag
gh release edit "$tag" --draft=false --latest
