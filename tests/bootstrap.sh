#!/usr/bin/env bash
set -euo pipefail

bootstrap="${1:?pass the path to install.sh}"
binary="${2:?pass the path to the release binary}"
version="$("$binary" --version | cut -d ' ' -f 2)"
root="$(mktemp -d)"
trap 'rm -rf "$root"' EXIT
export HOME="$root/home" PATH="$root/stubs:$PATH" ASSETS="$root/assets"
mkdir -p "$ASSETS" "$root/stubs"
architecture="$(uname -m)"
[[ "$architecture" != arm64 ]] || architecture=aarch64
asset="kornik-$architecture-apple-darwin"
cp "$binary" "$ASSETS/$asset"
(cd "$ASSETS" && shasum -a 256 "$asset" > "$asset.sha256")
cat > "$root/stubs/curl" <<'STUB'
#!/usr/bin/env bash
set -euo pipefail
while [[ "$1" != --output ]]; do shift; done
target="$2"
shift 2
[[ "$1" == -- ]]
url="$2"
[[ "$url" == "https://github.com/kornicameister/kornik/releases/download/v$TEST_VERSION/"* ]]
name="${url##*/}"
[[ "$name" != "${FAIL_ASSET:-}" ]] || exit 22
cp "$ASSETS/$name" "$target"
STUB
chmod +x "$root/stubs/curl"
export TEST_VERSION="$version"

bash "$bootstrap" "$version"
installed="$HOME/.local/bin/kornik"
cmp "$binary" "$installed"
[[ "$("$installed" --version)" == "kornik $version" ]]

for failing in "$asset" "$asset.sha256"; do
    if FAIL_ASSET="$failing" bash "$bootstrap" "v$version"; then
        echo 'A failed download must fail bootstrap' >&2
        exit 1
    fi
    cmp "$binary" "$installed"
done
printf 'modified payload\n' >> "$ASSETS/$asset"
if bash "$bootstrap" "v$version"; then
    echo 'A bad checksum must fail bootstrap' >&2
    exit 1
fi
cmp "$binary" "$installed"
shopt -s nullglob
staged=("$HOME"/.local/bin/.kornik-install.*)
[[ ${#staged[@]} == 0 ]]
