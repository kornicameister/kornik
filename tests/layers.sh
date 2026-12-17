#!/usr/bin/env bash
set -euo pipefail

kornik="${1:?pass the path to the Kornik binary}"
root="$(mktemp -d)"
trap 'rm -rf "$root"' EXIT
export HOME="$root/home" XDG_CONFIG_HOME="$root/local"
unset KORNIK_PROFILES_FILE
repo="$root/repo"
mkdir -p "$HOME" "$XDG_CONFIG_HOME/kornik" "$repo"
for file in base shared team platform selected private added; do printf '%s\n' "$file" > "$repo/$file"; done
cat > "$repo/kornik.toml" <<'TOML'
[profile]
command = ["./profile"]

[[components]]
name = "files"
links = [{ source = "base", target = "winner" }, { source = "shared", target = "retained" }]
apply = [["sh", "-c", 'echo base >> "$HOME/effects"']]

[profiles.example]
extends = ["general", "mac"]

[[profiles.example.components]]
name = "files"
links = [{ source = "selected", target = "winner" }]

[[profiles.general.components]]
name = "files"
links = [{ source = "team", target = "winner" }, { source = "added", target = "from-team" }]
apply = [["sh", "-c", 'echo general >> "$HOME/effects"']]

[profiles.mac]
extends = ["general"]

[[profiles.mac.components]]
name = "files"
links = [{ source = "platform", target = "winner" }]
apply = []
TOML
cat > "$repo/profile" <<'SH'
#!/bin/sh
printf 'example\n'
SH
chmod +x "$repo/profile"
cat > "$XDG_CONFIG_HOME/kornik/profiles.toml" <<'TOML'
[[profiles.example.components]]
name = "files"
links = [{ source = "private", target = "winner" }]
TOML

run() { "$kornik" --config "$repo/kornik.toml" "$@"; }
run plan --component files | grep -F "$repo/private"
[[ -z "$(ls -A "$HOME")" ]]
run apply --component files
[[ "$(cat "$HOME/winner")" == private ]]
[[ "$(cat "$HOME/retained")" == shared ]]
[[ "$(cat "$HOME/from-team")" == added ]]
[[ ! -e "$HOME/effects" ]]

cat > "$XDG_CONFIG_HOME/kornik/profiles.toml" <<'TOML'
[[profiles.example.components]]
name = "files"
links = [{ source = "selected", target = "winner" }]
TOML
run plan --component files | grep -F "relink "
[[ "$(cat "$HOME/winner")" == private ]]
run apply --component files
[[ "$(cat "$HOME/winner")" == selected ]]

cat > "$XDG_CONFIG_HOME/kornik/profiles.toml" <<'TOML'
[profiles.mac]
extends = ["example"]
TOML
if run plan > "$root/cycle" 2>&1; then
    echo 'Profiles with a cycle must be rejected' >&2
    exit 1
fi
grep -F 'profile cycle' "$root/cycle"

cat > "$XDG_CONFIG_HOME/kornik/profiles.toml" <<'TOML'
[profiles.example]
extends = ["absent"]
TOML
if run plan > "$root/missing" 2>&1; then
    echo 'Profiles with a missing parent must be rejected' >&2
    exit 1
fi
grep -F 'unknown profile layer absent' "$root/missing"

mkdir -p "$repo/nested/child" "$repo/profiles" "$root/elsewhere"
rm "$HOME/winner"
cat > "$repo/profiles/kornik.toml" <<'TOML'
[[profiles.example.components]]
name = "files"
links = [{ source = "private", target = "winner" }]
TOML
run plan --component files | grep -F "$repo/private"
("$kornik" --repo "$repo" plan --component files) | grep -F "$repo/private"
(cd "$repo/nested/child" && "$kornik" plan --component files) | grep -F "$repo/private"
ln -s "$repo" "$HOME/.dotfiles"
(cd "$root/elsewhere" && "$kornik" plan --component files) | grep -F "$repo/private"
if "$kornik" --repo "$repo" --config "$repo/kornik.toml" plan > "$root/error" 2>&1; then
    echo 'Repo and config arguments must be mutually exclusive' >&2
    exit 1
fi
grep -F -- 'cannot be used with' "$root/error"

mv "$repo/profiles/kornik.toml" "$root/private-overlay.toml"
ln -s "$root/missing-overlay" "$repo/profiles/kornik.toml"
if run plan > "$root/error" 2>&1; then
    echo 'A broken checkout overlay must not fall back silently' >&2
    exit 1
fi
grep -F 'profiles/kornik.toml' "$root/error"
KORNIK_PROFILES_FILE="$root/private-overlay.toml" run plan --component files | grep -F "$repo/private"

if KORNIK_PROFILES_FILE="$root/private-overlay.toml" "$kornik" --repo "$repo" plan --repo="$repo" > "$root/error" 2>&1; then
    echo 'Duplicate repo selectors must be rejected across subcommand boundaries' >&2
    exit 1
fi
grep -F 'choose one of --repo or --config, once' "$root/error"
