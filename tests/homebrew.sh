#!/usr/bin/env bash
set -euo pipefail

generator="${1:?pass the formula generator path}"
binary="${2:?pass the native release binary path}"
root="$(mktemp -d)"
tap=kornik-test/fixture
formula="$tap/kornik"
tapped=
export HOMEBREW_CACHE="$root/cache" HOMEBREW_LOGS="$root/logs" HOMEBREW_TEMP="$root/tmp"
export HOMEBREW_NO_AUTO_UPDATE=1 HOMEBREW_NO_INSTALL_FROM_API=1 HOMEBREW_NO_ANALYTICS=1

cleanup() {
    if [[ -n "$tapped" ]]; then
        if brew list --formula kornik >/dev/null 2>&1; then brew uninstall --force "$formula"; fi
        brew untap "$tap"
    fi
    rm -rf -- "$root"
}
trap cleanup EXIT

installed_taps="$(brew tap)"
if grep -Fxq "$tap" <<< "$installed_taps" || brew list --formula kornik >/dev/null 2>&1; then
    echo 'Run the formula test with an isolated Homebrew installation.' >&2
    exit 1
fi

version="$("$binary" --version | cut -d ' ' -f 2)"
arm=kornik-aarch64-apple-darwin
intel=kornik-x86_64-apple-darwin
mkdir -p -- "$root/assets" "$root/tap/Formula" "$root/tmp"
case "$(uname -m)" in
    arm64) native="$arm"; foreign="$intel" ;;
    x86_64) native="$intel"; foreign="$arm" ;;
    *) exit 1 ;;
esac

cp -- "$binary" "$root/assets/$native"
printf 'This fixture belongs to the other architecture.\n' > "$root/assets/$foreign"
(cd "$root/assets" && shasum -a 256 "$arm" > "$arm.sha256" && shasum -a 256 "$intel" > "$intel.sha256")
# Use local assets so this test can run before the public release exists.
bash "$generator" "v$version" "$root/assets" |
    sed "s|https://github.com/kornicameister/kornik/releases/download/v$version|file://$root/assets|g" > "$root/tap/Formula/kornik.rb"
git -C "$root/tap" init -q -b main
git -C "$root/tap" add Formula/kornik.rb
git -C "$root/tap" -c user.name='Kornik Test' -c user.email='test@example.invalid' commit -qm 'Add the fixture formula'

brew tap "$tap" "file://$root/tap"
tapped=yes
brew install --formula "$formula"
installed="$(brew --prefix "$formula")/bin/kornik"
cmp -- "$binary" "$installed"
[[ "$("$installed" --version)" == "kornik $version" ]]
brew test "$formula"
