#!/usr/bin/env bash
set -euo pipefail

kornik="${1:?pass the path to the Kornik binary}"
root="$(mktemp -d)"
trap 'rm -rf "$root"' EXIT
export HOME="$root/home" GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
checkout="$root/repo"
mkdir -p "$checkout/assets" "$HOME"
printf 'settings\n' > "$checkout/assets/settings"
cat > "$checkout/kornik.toml" <<'TOML'
[profile]
command = ["./profile"]

[[components]]
name = "files"
directories = [{ path = ".config", mode = 0o750 }]
links = [{ source = "assets/settings", target = ".config/settings" }]
clean = ["."]

[[components]]
name = "packages"
requires_profile = true
apply = [["sh", "-c", 'printf "%s" "$DOTFILES_PROFILE" > "$HOME/packages.applied"']]
upgrade = [["sh", "-c", 'printf "%s" "$DOTFILES_PROFILE" > "$HOME/packages.upgraded"']]

[[components]]
name = "source"
sources = ["source"]
TOML
cat > "$checkout/profile" <<'SH'
#!/bin/sh
case "${1:-}" in
  status) printf 'profile\texample\nlast_success_revision\tnone\n' ;;
  plan) printf 'profile\texample\n' ;;
  '') printf 'example\n' ;;
  *) exit 2 ;;
esac
SH
chmod +x "$checkout/profile"
run() { "$kornik" --config "$checkout/kornik.toml" "$@"; }

run profile | grep -Fx $'last_success_revision\tnone'
run plan --component files | grep -F '.config/settings'
[[ ! -e "$HOME/.config" ]]
if run apply; then
    echo 'apply must require a selection' >&2
    exit 1
fi

mkdir "$HOME/.config"
printf 'local data' > "$HOME/.config/settings"
ln -s "$checkout/assets/removed" "$HOME/stale"
ln -s "$root/unmanaged" "$HOME/unmanaged"
if run apply --all >"$root/conflict" 2>&1; then
    echo 'apply must reject an existing file' >&2
    exit 1
fi
grep -F '.config/settings' "$root/conflict"
[[ "$(cat "$HOME/.config/settings")" == 'local data' ]]
[[ -L "$HOME/stale" && -L "$HOME/unmanaged" && ! -e "$HOME/packages.applied" ]]
rm "$HOME/.config/settings"
rmdir "$HOME/.config"

run apply --component files
[[ "$(readlink "$HOME/.config/settings")" == "$checkout/assets/settings" ]]
[[ ! -L "$HOME/stale" && -L "$HOME/unmanaged" && ! -e "$HOME/packages.applied" ]]
run apply --component files
run apply --component packages
[[ "$(cat "$HOME/packages.applied")" == example ]]
run upgrade --component packages
[[ "$(cat "$HOME/packages.upgraded")" == example ]]

git init -q "$root/upstream"
git -C "$root/upstream" -c user.email=fixture@example.invalid -c user.name=Fixture commit -qm initial --allow-empty
git clone -q "$root/upstream" "$checkout/source"
git -C "$root/upstream" -c user.email=fixture@example.invalid -c user.name=Fixture commit -qm newer --allow-empty
old_head="$(git -C "$checkout/source" rev-parse HEAD)"
new_head="$(git -C "$root/upstream" rev-parse HEAD)"
printf 'local data' > "$checkout/source/dirty"
if run sync --component source; then
    echo 'sync must reject a dirty checkout' >&2
    exit 1
fi
[[ "$(git -C "$checkout/source" rev-parse HEAD)" == "$old_head" ]]
[[ "$(cat "$checkout/source/dirty")" == 'local data' ]]
rm "$checkout/source/dirty"
run sync --component source
[[ "$(git -C "$checkout/source" rev-parse HEAD)" == "$new_head" ]]

git -C "$checkout/source" -c user.email=fixture@example.invalid -c user.name=Fixture commit -qm local --allow-empty
git -C "$root/upstream" -c user.email=fixture@example.invalid -c user.name=Fixture commit -qm diverged --allow-empty
local_head="$(git -C "$checkout/source" rev-parse HEAD)"
if run sync --component source; then
    echo 'sync must reject diverged history' >&2
    exit 1
fi
[[ "$(git -C "$checkout/source" rev-parse HEAD)" == "$local_head" ]]

cat > "$checkout/invalid.toml" <<'TOML'
[[components]]
name = "invalid"
apply = [[]]
TOML
if "$kornik" --config "$checkout/invalid.toml" apply --all > "$root/error" 2>&1; then
    echo 'A command without an executable must be rejected' >&2
    exit 1
fi
grep -F 'command needs an executable' "$root/error"
