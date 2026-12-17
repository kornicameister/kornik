#!/usr/bin/env bash
set -euo pipefail

mode="${1:?pass publish or download}"
tag="${2:?pass the release tag}"
directory="${3:?pass the asset directory}"
repository="${GITHUB_REPOSITORY:?set GITHUB_REPOSITORY}"
scripts="$(cd -- "$(dirname -- "$0")" && pwd)"
arm=kornik-aarch64-apple-darwin
intel=kornik-x86_64-apple-darwin
assets=("$arm" "$arm.sha256" "$intel" "$intel.sha256" install.sh)

fail() { printf 'Kornik release %s: %s\n' "$tag" "$*" >&2; exit 1; }

[[ "$mode" == publish || "$mode" == download ]] || fail 'Choose publish or download.'
[[ "$tag" =~ ^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]] || fail 'Invalid release tag.'
work="$(mktemp -d)"
trap 'rm -rf -- "$work"' EXIT
git show "refs/tags/$tag:install.sh" > "$work/tag-install.sh"

verify() {
    bash "$scripts/generate-formula.sh" "$tag" "$1" >/dev/null
    cmp -s "$1/install.sh" "$work/tag-install.sh" || fail 'The installer differs from install.sh at the release tag.'
}

download_asset() {
    local asset="$1" target="$2" digest expected
    expected="$(jq -er --arg name "$asset" '.assets[] | select(.name == $name and .state == "uploaded") | .digest' <<< "$release")" ||
        fail "Missing uploaded asset $asset."
    [[ "$expected" =~ ^sha256:[0-9a-f]{64}$ ]] || fail "Missing release SHA-256 for $asset."
    gh release download "$tag" --repo "$repository" --pattern "$asset" --dir "$target"
    digest="$(shasum -a 256 < "$target/$asset" | cut -d ' ' -f 1)"
    [[ "sha256:$digest" == "$expected" ]] || fail "The release SHA-256 does not match $asset."
}

download_release() {
    local target="$1" asset
    jq -e '.draft == false and .prerelease == false' <<< "$release" >/dev/null ||
        fail 'A published, stable release is required.'
    mkdir -- "$target"
    for asset in "${assets[@]}"; do
        download_asset "$asset" "$target"
    done
    verify "$target"
}

if [[ "$mode" == download ]]; then
    [[ ! -e "$directory" && ! -L "$directory" ]] || fail "Download destination already exists: $directory."
    release="$(gh api "repos/$repository/releases/tags/$tag")"
    download_release "$work/published"
    mv -- "$work/published" "$directory"
    exit 0
fi

# Listing releases includes drafts and distinguishes a missing release from an API error.
list_release() {
    gh api --paginate --slurp "repos/$repository/releases?per_page=100" | jq -ce --arg tag "$tag" '
        [.[][] | select(.tag_name == $tag)] |
        if length == 0 then {}
        elif length == 1 then .[0]
        else error("Multiple releases for " + $tag)
        end
    '
}

release="$(list_release)"
if jq -e '.draft == false' <<< "$release" >/dev/null; then
    download_release "$work/published"
    printf 'Verified existing release %s.\n' "$tag"
    exit 0
fi

verify "$directory"
if [[ "$release" == '{}' ]]; then
    gh release create "$tag" --repo "$repository" --verify-tag --draft --generate-notes
    release="$(list_release)"
fi
jq -e '.draft == true and .prerelease == false' <<< "$release" >/dev/null || fail 'Expected a stable draft release.'

# Resume a partial draft without replacing any uploaded bytes.
mkdir -- "$work/draft"
missing=()
for asset in "${assets[@]}"; do
    if jq -e --arg name "$asset" '.assets[] | select(.name == $name)' <<< "$release" >/dev/null; then
        download_asset "$asset" "$work/draft"
    else
        cp -- "$directory/$asset" "$work/draft/"
        missing+=("$work/draft/$asset")
    fi
done
verify "$work/draft"
if (( ${#missing[@]} )); then
    gh release upload "$tag" --repo "$repository" "${missing[@]}"
fi
release="$(list_release)"
jq -e '.draft == true and .prerelease == false' <<< "$release" >/dev/null || fail 'Expected a stable draft release.'
mkdir -- "$work/uploaded"
for asset in "${assets[@]}"; do
    download_asset "$asset" "$work/uploaded"
done
verify "$work/uploaded"
gh release edit "$tag" --repo "$repository" --draft=false
