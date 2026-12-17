#!/usr/bin/env bash
set -euo pipefail

kornik="${1:?pass Kornik binary}"
root="$(cd "$(mktemp -d)" && pwd -P)"
trap 'rm -rf "$root"' EXIT
export HOME="$root/home" XDG_CONFIG_HOME="$root/home/.config" XDG_DATA_HOME="$root/data"
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
export GIT_AUTHOR_NAME=Fixture GIT_AUTHOR_EMAIL=fixture@example.invalid
export GIT_COMMITTER_NAME="$GIT_AUTHOR_NAME" GIT_COMMITTER_EMAIL="$GIT_AUTHOR_EMAIL"
repo="$root/config"
remote="$root/remote"
active="$HOME/checkouts/fish"
mkdir -p "$HOME" "$repo"
git init -q -b main "$remote"
printf 'first\n' > "$remote/config.fish"
printf 'fish_variables\n' > "$remote/.gitignore"
git -C "$remote" add .
git -C "$remote" commit -qm first
first="$(git -C "$remote" rev-parse HEAD)"
cat > "$repo/kornik.toml" <<TOML
[[components]]
name = "fish"
source = "git+file://$remote#main"
checkout = "checkouts/fish"
links = [{ source = ".", target = ".config/fish" }]
verify = [["./verify"]]
upgrade = [["./activate"]]
TOML
cat > "$repo/verify" <<'VERIFY'
#!/bin/sh
set -eu
test -f "$KORNIK_SOURCE_CHECKOUT/config.fish"
test ! -f "$KORNIK_SOURCE_CHECKOUT/reject"
VERIFY
cat > "$repo/activate" <<'ACTIVATE'
#!/bin/sh
set -eu
case "${KORNIK_FIXTURE_FAILURE:-}" in
    activate) exit 42 ;;
    lockfile) chmod u-w . ;;
    interrupt) kill -KILL "$PPID" ;;
esac
ACTIVATE
chmod +x "$repo/verify" "$repo/activate"

pin() { printf '[pins]\nfish = "%s"\n' "$1" > "$repo/kornik.lock.toml"; }
locked() { grep -Fx "fish = \"$1\"" "$repo/kornik.lock.toml" >/dev/null; }
run() { "$kornik" --repo "$repo" "$@" --component fish; }
fails() {
    local diagnostic="$1"
    shift
    if run "$@" > "$root/error" 2>&1; then
        echo "unexpected success: $*" >&2
        exit 1
    fi
    grep -F "$diagnostic" "$root/error"
}
head_is() { [[ "$(git -C "$active" rev-parse HEAD)" == "$1" ]]; }

fails 'missing pin' apply
pin "$first"
run plan > "$root/plan"
grep -F "$first" "$root/plan"
grep -F "$active" "$root/plan"
[[ ! -e "$active" && ! -e "$XDG_DATA_HOME" && ! -e "$HOME/.config" ]]
mkdir "$HOME/.config"
printf 'local configuration' > "$HOME/.config/fish"
fails 'destination conflicts' apply
[[ "$(cat "$HOME/.config/fish")" == 'local configuration' && ! -e "$active" && ! -e "$XDG_DATA_HOME" ]]
rm "$HOME/.config/fish"

run apply
run apply
head_is "$first"
[[ "$(readlink "$HOME/.config/fish")" == "$active" ]]
locked "$first"

printf 'second\n' > "$remote/config.fish"
git -C "$remote" commit -qam second
second="$(git -C "$remote" rev-parse HEAD)"
fails 'run sync' upgrade
run sync
head_is "$first"
locked "$first"
printf 'edited' > "$active/config.fish"
fails 'local changes' upgrade
head_is "$first"
git -C "$active" checkout -- config.fish
git -C "$active" remote set-url origin "$repo"
fails 'origin differs' apply
git -C "$active" remote set-url origin "file://$remote"
printf 'local variables\n' > "$active/fish_variables"
run upgrade
head_is "$second"
locked "$second"
[[ "$(cat "$HOME/.config/fish/config.fish")" == second ]]
[[ "$(cat "$active/fish_variables")" == 'local variables' ]]
run upgrade

touch "$remote/reject"
git -C "$remote" add reject
git -C "$remote" commit -qm reject
run sync
fails 'verify' upgrade
head_is "$second"
locked "$second"
[[ ! -e "$active/reject" ]]

git -C "$remote" checkout -q --detach "$first"
git -C "$remote" commit -qm diverged --allow-empty
git -C "$remote" branch -f main HEAD
run sync
fails 'not a descendant' upgrade
head_is "$second"
locked "$second"

moved="$root/managed-fish"
mv "$active" "$moved"
git clone -q "file://$remote" "$active"
git -C "$active" fetch -q "$moved" "$second"
git -C "$active" checkout -q --detach "$second"
fails 'adopt' apply
run adopt
run apply
head_is "$second"

git -C "$remote" checkout -q -B main "$second"
printf 'third\n' > "$remote/config.fish"
git -C "$remote" commit -qam third
third="$(git -C "$remote" rev-parse HEAD)"
run sync

KORNIK_FIXTURE_FAILURE=activate fails 'activate Git source fish' upgrade
head_is "$second"
locked "$second"
[[ "$(cat "$HOME/.config/fish/config.fish")" == second ]]

KORNIK_FIXTURE_FAILURE=lockfile fails 'write ' upgrade
chmod u+w "$repo"
head_is "$second"
locked "$second"

if KORNIK_FIXTURE_FAILURE=interrupt run upgrade > "$root/interrupted" 2>&1; then
    echo 'activation must be interrupted' >&2
    exit 1
fi
head_is "$third"
locked "$second"
run plan | grep -F 'interrupted transaction pending recovery'
head_is "$third"
fails 'run apply to recover' sync
head_is "$third"
run apply
head_is "$second"
locked "$second"
run upgrade
head_is "$third"
locked "$third"

# Two config checkouts get distinct default locations even with identical manifests.
for config in "$root/one" "$root/two"; do
    mkdir -p "$config"
    sed '/^checkout = /d; /\.\/verify/d; /\.\/activate/d; /links = /d' "$repo/kornik.toml" > "$config/kornik.toml"
    cp "$repo/kornik.lock.toml" "$config/kornik.lock.toml"
    "$kornik" --repo "$config" apply --component fish
done
[[ "$(find "$XDG_DATA_HOME/kornik/sources" -path '*/checkouts/fish/config.fish' | wc -l | tr -d ' ')" == 2 ]]

mkdir -p "$root/one/profiles"
printf '[checkouts]\nfish = "local-override/fish"\n' > "$root/one/profiles/kornik-sources.toml"
"$kornik" --repo "$root/one" apply --component fish
[[ "$(git -C "$HOME/local-override/fish" rev-parse HEAD)" == "$third" ]]
