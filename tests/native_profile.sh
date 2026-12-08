#!/usr/bin/env bash
set -euo pipefail

kornik="${1:?pass the path to the Kornik binary}"
root="$(cd "$(mktemp -d)" && pwd -P)"
trap 'rm -rf "$root"' EXIT
export HOME="$root/home" XDG_CONFIG_HOME="$root/config with spaces" XDG_STATE_HOME="$root/state"
export PATH="$root/stubs:$PATH"
unset DOTFILES_PROFILE_MAP DOTFILES_BREW_BASE DOTFILES_BREW_PROFILES KORNIK_PROFILES_FILE
repo="$root/repo"
mkdir -p "$HOME" "$repo" "$root/stubs" "$XDG_CONFIG_HOME/dotfiles/profiles/example"
config="$XDG_CONFIG_HOME/dotfiles"
profile_manifest="$config/profiles/example/Brewfile"
printf '# root fixture must not be used by default\n' > "$repo/Brewfile"
printf '# local base\n' > "$config/Brewfile"
printf '# profile\n' > "$profile_manifest"
cat > "$repo/kornik.toml" <<'TOML'
[profile]
kind = "dotfiles"

[[components]]
name = "packages"
requires_profile = true
apply = [["sh", "-c", 'printf "%s" "$DOTFILES_PROFILE" > "$HOME/selected"']]
TOML
cat > "$root/stubs/ioreg" <<'SH'
#!/bin/sh
[ "$*" = "-rd1 -c IOPlatformExpertDevice" ] || exit 2
printf '  "IOPlatformUUID" = "%s"\n' aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee
SH
chmod +x "$root/stubs/ioreg"
fingerprint="$(printf '%s' AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE | shasum -a 256 | cut -d ' ' -f 1)"
printf '%s\texample\n' "$fingerprint" > "$config/profile-map.tsv"

run() { "$kornik" --config "$repo/kornik.toml" "$@"; }
run plan | grep -Fx "$(printf 'base_brewfile\t%s' "$config/Brewfile")"
run profile | grep -Fx $'last_success_revision\tnone'
[[ ! -e "$XDG_STATE_HOME" && ! -e "$HOME/selected" ]]
run apply --component packages
[[ "$(cat "$HOME/selected")" == example ]]

revision="$(printf 'synthetic revision' | shasum -a 256 | cut -d ' ' -f 1)"
mkdir -p "$XDG_STATE_HOME/dotfiles"
printf '%s\t%s\n' previous "$revision" > "$XDG_STATE_HOME/dotfiles/homebrew.tsv"
run profile | grep -Fx "$(printf 'last_success_revision\t%s' "$revision")"
rm "$config/Brewfile"
if run plan >"$root/error" 2>&1; then
    echo 'Missing local base Brewfile must stop planning' >&2
    exit 1
fi
grep -F 'Base Brewfile is missing or unreadable' "$root/error"
ln -s "$root/missing" "$config/Brewfile"
if run plan >"$root/error" 2>&1; then
    echo 'A dangling explicit local manifest must not fall through to the repository' >&2
    exit 1
fi
grep -F 'Base Brewfile is missing or unreadable' "$root/error"
DOTFILES_BREW_BASE="$repo/Brewfile" run plan | grep -Fx "$(printf 'base_brewfile\t%s' "$repo/Brewfile")"

printf '%s\texample\n' "$fingerprint" >> "$config/profile-map.tsv"
if run profile >"$root/error" 2>&1; then
    echo 'Duplicate workstation registrations must be rejected' >&2
    exit 1
fi
grep -F 'Workstation has multiple registrations' "$root/error"

checkout_profiles="$repo/profiles"
mkdir -p "$checkout_profiles/local"
printf '%s\tlocal\n' "$fingerprint" > "$checkout_profiles/profile-map.tsv"
printf '# checkout layout\n' > "$checkout_profiles/Brewfile"
printf '# local profile\n' > "$checkout_profiles/local/Brewfile"
run plan | grep -Fx $'profile\tlocal'
run plan | grep -Fx "$(printf 'base_brewfile\t%s' "$checkout_profiles/Brewfile")"
run plan | grep -Fx "$(printf 'profile_brewfile\t%s' "$checkout_profiles/local/Brewfile")"
rm "$checkout_profiles/Brewfile"
if run plan >"$root/error" 2>&1; then
    echo 'Missing local base Brewfile must stop planning' >&2
    exit 1
fi
grep -F 'Base Brewfile is missing or unreadable' "$root/error"
rm "$checkout_profiles/profile-map.tsv"
ln -s "$root/missing-map" "$checkout_profiles/profile-map.tsv"
if run profile >"$root/error" 2>&1; then
    echo 'A dangling checkout mapping must not fall through to the other profile layout' >&2
    exit 1
fi
grep -F "$checkout_profiles/profile-map.tsv" "$root/error"

rm "$checkout_profiles/profile-map.tsv"
printf '%s\tlocal\n' "$fingerprint" > "$checkout_profiles/profile-map.tsv"
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
export GIT_AUTHOR_NAME='Fixture' GIT_AUTHOR_EMAIL='fixture@example.invalid'
export GIT_COMMITTER_NAME="$GIT_AUTHOR_NAME" GIT_COMMITTER_EMAIL="$GIT_AUTHOR_EMAIL"
upstream="$root/upstream"
registry="$root/private registry"
git init --quiet -b main "$upstream"
mkdir -p "$upstream/common"
printf '# registry base\n' > "$upstream/common/Brewfile"
git -C "$upstream" add .
git -C "$upstream" commit --quiet -m 'Add shared manifest'
git clone --quiet "$upstream" "$registry"
printf '%s\n' "$registry" > "$checkout_profiles/homebrew-registry"
cat >> "$repo/kornik.toml" <<'TOML'

[[components]]
name = "homebrew"
requires_profile = true
sync_profile_registry = true

[profiles.local]
TOML
mkdir -p "$upstream/local"
printf '# registry profile\n' > "$upstream/local/Brewfile"
git -C "$upstream" add .
git -C "$upstream" commit --quiet -m 'Add selected manifest'

original_revision="$(git -C "$registry" rev-parse HEAD)"
printf 'local edits\n' > "$registry/dirty"
if run sync --component homebrew >"$root/error" 2>&1; then
    echo 'Sync must refuse a dirty registry' >&2
    exit 1
fi
grep -F 'Git source has local changes:' "$root/error"
[[ "$(git -C "$registry" rev-parse HEAD)" == "$original_revision" ]]
[[ "$(cat "$registry/dirty")" == "local edits" && ! -e "$registry/local/Brewfile" ]]
rm "$registry/dirty"
run sync --component homebrew
[[ "$(git -C "$registry" rev-parse HEAD)" == "$(git -C "$upstream" rev-parse HEAD)" ]]
run plan --component homebrew > "$root/registry-plan"
grep -Fx "$(printf 'base_brewfile\t%s' "$registry/common/Brewfile")" "$root/registry-plan"
grep -Fx "$(printf 'profile_brewfile\t%s' "$registry/local/Brewfile")" "$root/registry-plan"
run profile | grep -Fx "$(printf 'last_success_revision\t%s' "$revision")"
