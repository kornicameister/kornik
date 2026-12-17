#!/usr/bin/env bash
set -euo pipefail

kornik="${1:?pass the path to the Kornik binary}"
root="$(mktemp -d)"
trap 'rm -rf "$root"' EXIT
export HOME="$root/home" PATH="$root/bin:$PATH" ASDF_LOG="$root/log"
export XDG_CONFIG_HOME="$root/config"
unset KORNIK_PROFILES_FILE
mkdir -p "$HOME" "$root/bin"
cat > "$root/kornik.toml" <<'TOML'
[[components]]
name = "files"
directories = [{ path = ".config" }]

[[components]]
name = "runtime"
tools = [
  { name = "installed", version = "1.2.3" },
  { name = "new", version = "2.3.4", plugin = "https://example.invalid/asdf-new.git" },
]
TOML
cat > "$root/bin/asdf" <<'STUB'
#!/bin/sh
printf '%s\n' "$*" >> "$ASDF_LOG"
if [ "$*" = 'plugin list' ]; then
    printf 'installed\n'
    if [ -f "$ASDF_LOG.added" ]; then printf 'new\n'; fi
fi
if [ "$*" = 'plugin add new https://example.invalid/asdf-new.git' ]; then
    touch "$ASDF_LOG.added"
fi
STUB
chmod +x "$root/bin/asdf"
run() { "$kornik" --config "$root/kornik.toml" "$@"; }

run plan --component runtime | grep -Fx '  asdf install new 2.3.4'
run apply --component files
[[ ! -e "$ASDF_LOG" ]]
run apply --component runtime
run upgrade --component runtime
expected='plugin list
install installed 1.2.3
plugin add new https://example.invalid/asdf-new.git
install new 2.3.4
plugin list
install installed 1.2.3
install new 2.3.4'
[[ "$(cat "$ASDF_LOG")" == "$expected" ]]
