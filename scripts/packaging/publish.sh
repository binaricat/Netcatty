#!/usr/bin/env bash
set -euo pipefail
repo=${GITHUB_REPOSITORY:?}
[[ "$repo" == binaricat/Netcatty && "$GITHUB_ACTOR" == binaricat && "$GITHUB_TRIGGERING_ACTOR" == binaricat ]] || exit 1
if [[ "$GITHUB_EVENT_NAME" == workflow_dispatch && "$GITHUB_REF" == refs/heads/main ]]; then
  tag=${RETRY_TAG:?}
  sha=${RETRY_SHA:?}
else
  tag=${GITHUB_REF_NAME:?}
  sha=${GITHUB_SHA:?}
  [[ "$GITHUB_EVENT_NAME" == push && "$GITHUB_REF" == "refs/tags/$tag" ]] || exit 1
fi
[[ "$(git rev-parse HEAD)" == "$sha" ]] || exit 1
policy="$(dirname "$0")/release.py"
channel=$(python3 "$policy" --channel "$tag")
case "$channel" in
  rc) prerelease=true; make_latest=false ;;
  stable) prerelease=false; make_latest=true ;;
  *) exit 1 ;;
esac
check_tag() {
  [[ "$(gh api "repos/$repo/git/ref/tags/$tag" --jq .object.sha)" == "$sha" ]] || exit 1
  # The tag was required to match main when the build started. Allow later
  # commits, but never publish a detached build or supersede a newer release.
  status=$(gh api "repos/$repo/compare/$sha...main" --jq .status)
  [[ "$status" == identical || "$status" == ahead ]] || exit 1
  latest=$(gh api "repos/$repo/releases/latest" --jq .tag_name)
  [[ $(python3 "$policy" --channel "$tag" "$latest") == "$channel" ]] || exit 1
}
check_tag
before=$latest
python3 "$policy" --inventory "$tag"
(cd release && sha256sum -c SHA256SUMS)
# Never adopt a partial draft or modify an existing public release on retry.
existing=$(gh api --paginate "repos/$repo/releases?per_page=100" --jq ".[] | select(.tag_name == \"$tag\") | .id")
[[ -z "$existing" ]] || exit 1
gh release create "$tag" --draft --verify-tag --prerelease="$prerelease" --latest=false \
  --title "Netcatty $tag" --notes-file release_notes.md
id=$(gh release view "$tag" --json databaseId,isDraft,isPrerelease,tagName \
  --jq "select(.isDraft and .isPrerelease == $prerelease and .tagName == \"$tag\") | .databaseId")
[[ $id =~ ^[1-9][0-9]*$ ]] || exit 1
gh release upload "$tag" release/*
gh api "repos/$repo/releases/$id/assets?per_page=100" | python3 "$policy" --verify-upload
check_tag
[[ $latest == "$before" ]] || exit 1
url="repos/$repo/releases/$id"
gh api "$url" | jq -e --arg tag "$tag" --argjson rc "$prerelease" \
  '.draft and .tag_name == $tag and .prerelease == $rc' >/dev/null
gh api -X PATCH "$url" -F draft=false -F prerelease="$prerelease" -f make_latest="$make_latest" |
  jq -e --arg tag "$tag" --argjson rc "$prerelease" \
    '(.draft == false) and .tag_name == $tag and .prerelease == $rc' >/dev/null
if [[ $channel == rc ]]; then
  [[ $(gh api "repos/$repo/releases/latest" --jq .tag_name) == "$before" ]] || exit 1
fi
