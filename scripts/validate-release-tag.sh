#!/usr/bin/env bash
set -euo pipefail

tag="${1:?pass the release tag}"
expected_commit="${2:-}"

if [[ ! "$tag" =~ ^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]]; then
    printf 'Invalid release tag: %s\n' "$tag" >&2
    exit 1
fi

git fetch --no-tags origin refs/heads/main:refs/remotes/origin/main "+refs/tags/$tag:refs/tags/$tag"
commit="$(git rev-parse --verify "refs/tags/$tag^{commit}")"
if [[ -n "$expected_commit" && "$commit" != "$(git rev-parse --verify "$expected_commit^{commit}")" ]]; then
    printf 'Release tag %s no longer points at %s\n' "$tag" "$expected_commit" >&2
    exit 1
fi
if ! git merge-base --is-ancestor "$commit" refs/remotes/origin/main; then
    printf 'Release tag %s must point to a commit reachable from main\n' "$tag" >&2
    exit 1
fi

version="$(git show "$commit:Cargo.toml" | awk '
    /^\[/ {package = ($0 == "[package]")}
    package && /^version[[:space:]]*=/ {split($0, field, "\""); print field[2]}
')"
if [[ "v$version" != "$tag" ]]; then
    printf 'Release tag %s does not match Cargo.toml version %s\n' "$tag" "$version" >&2
    exit 1
fi
