#!/usr/bin/env bash
set -euo pipefail
repo=${GITHUB_REPOSITORY:?}
[[ "$repo" == binaricat/Netcatty && "$GITHUB_ACTOR" == binaricat ]] || exit 1
if [[ "$GITHUB_EVENT_NAME" == workflow_dispatch && "$GITHUB_REF" == refs/heads/main ]]; then
  tag=${RETRY_TAG:?}
  sha=${RETRY_SHA:?}
else
  tag=${GITHUB_REF_NAME:?}
  sha=${GITHUB_SHA:?}
  [[ "$GITHUB_EVENT_NAME" == push && "$GITHUB_REF" == "refs/tags/$tag" ]] || exit 1
fi
[[ "$(git rev-parse HEAD)" == "$sha" ]] || exit 1
check_tag() {
  [[ "$(gh api "repos/$repo/git/ref/tags/$tag" --jq .object.sha)" == "$sha" ]] || exit 1
  # The tag was required to match main when the build started. Allow later
  # commits, but never publish a detached build or supersede a newer release.
  status=$(gh api "repos/$repo/compare/$sha...main" --jq .status)
  [[ "$status" == identical || "$status" == ahead ]] || exit 1
  latest=$(gh api "repos/$repo/releases/latest" --jq .tag_name)
  python3 - "$tag" "$latest" <<'PY'
import re, sys
def version(tag):
    if not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+", tag):
        raise ValueError("Expected a stable release tag")
    return tuple(map(int, tag[1:].split(".")))
if version(sys.argv[1]) <= version(sys.argv[2]):
    sys.exit("A matching or newer release is already public")
PY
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
