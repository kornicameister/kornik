#!/usr/bin/env bash
set -euo pipefail

fail() { printf 'kornik install: %s\n' "$*" >&2; exit 1; }

[[ $# == 1 ]] || fail 'Usage: install.sh VERSION'
version="${1#v}"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail 'Specify a release version such as 0.1.0.'
[[ "$(uname -s)" == Darwin ]] || fail 'Prebuilt artifacts are available for macOS.'
architecture="$(uname -m)"
case "$architecture" in
    arm64) architecture=aarch64 ;;
    x86_64) ;;
    *) fail "Unsupported macOS architecture: $architecture" ;;
esac
asset="kornik-$architecture-apple-darwin"
base_url="https://github.com/kornicameister/kornik/releases/download/v$version"
install_dir="${KORNIK_INSTALL_DIR:-$HOME/.local/bin}"
temporary="$(mktemp -d "${TMPDIR:-/tmp}/kornik-install.XXXXXX")"
staged=
cleanup() {
    [[ -z "$staged" ]] || rm -f -- "$staged"
    rm -rf -- "$temporary"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
umask 077

curl -fsSL --proto '=https' --proto-redir '=https' --output "$temporary/$asset" -- "$base_url/$asset" ||
    fail "Could not download $asset for v$version."
curl -fsSL --proto '=https' --proto-redir '=https' --output "$temporary/$asset.sha256" -- "$base_url/$asset.sha256" ||
    fail "Could not download the checksum for $asset."
expected="$(awk -v asset="$asset" 'NR == 1 && NF == 2 && $2 == asset {digest = $1} END {if (NR == 1) print digest}' "$temporary/$asset.sha256")"
[[ "$expected" =~ ^[0-9a-f]{64}$ ]] || fail "Invalid checksum manifest for $asset."
actual="$(shasum -a 256 < "$temporary/$asset" | cut -d ' ' -f 1)"
[[ "$actual" == "$expected" ]] || fail "Checksum verification failed for $asset."

mkdir -p -- "$install_dir"
destination="$install_dir/kornik"
[[ ! -L "$destination" && ( ! -e "$destination" || -f "$destination" ) ]] ||
    fail "Installation destination is occupied by a non-regular file: $destination"
staged="$(mktemp "$install_dir/.kornik-install.XXXXXX")"
cp -- "$temporary/$asset" "$staged"
chmod 0755 "$staged"
# Keep the existing executable until the same-directory rename.
mv -f -- "$staged" "$destination"
staged=
printf 'Installed Kornik %s at %s\n' "$version" "$destination"
