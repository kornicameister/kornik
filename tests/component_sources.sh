#!/usr/bin/env bash
set -euo pipefail

kornik="${1:?pass the path to Kornik}"
root="$(cd "$(mktemp -d)" && pwd -P)"
trap 'rm -rf "$root"' EXIT
export HOME="$root/home" XDG_DATA_HOME="$root/data"
export CURL_FIXTURE_COUNT="$root/curl-count"
repo="$root/config"
mkdir -p "$HOME" "$repo/assets" "$root/bin"
printf 'local settings\n' > "$repo/assets/local file"
printf 'remote settings\n' > "$root/expected"
sha="$(shasum -a 256 < "$root/expected" | cut -d' ' -f1)"
cat > "$repo/kornik.toml" <<TOML
[[components]]
name = "local"
source = "file://./assets"
links = [{ source = "local file", target = ".config/local" }]

[[components]]
name = "asset"
source = "https://example.invalid/settings#sha256=$sha"
links = [{ source = ".", target = ".config/remote" }]
TOML
cat > "$root/bin/curl" <<'STUB'
#!/usr/bin/env bash
set -euo pipefail
[[ "$*" == *'--proto =https --proto-redir =https'* ]]
while [[ "$1" != --output ]]; do shift; done
output="$2"
shift 2
[[ "$*" == '--url https://example.invalid/settings' ]]
printf '%s\n' call >> "$CURL_FIXTURE_COUNT"
printf '%s settings\n' "${CURL_FIXTURE_CONTENT:-remote}" > "$output"
STUB
chmod +x "$root/bin/curl"
export PATH="$root/bin:$PATH"
run() { "$kornik" --repo "$repo" "$@"; }

run plan
[[ ! -e "$XDG_DATA_HOME" && ! -e "$HOME/.config" && ! -e "$CURL_FIXTURE_COUNT" ]]
run apply --component local
[[ "$(cat "$HOME/.config/local")" == 'local settings' && ! -e "$CURL_FIXTURE_COUNT" ]]
printf 'conflict' > "$HOME/.config/remote"
if run apply --component asset > "$root/error" 2>&1; then exit 1; fi
grep -F 'destination conflicts' "$root/error"
[[ "$(cat "$HOME/.config/remote")" == conflict && ! -e "$CURL_FIXTURE_COUNT" ]]
rm "$HOME/.config/remote"

if CURL_FIXTURE_CONTENT=wrong run apply --component asset > "$root/error" 2>&1; then exit 1; fi
grep -F 'SHA-256 mismatch' "$root/error"
[[ ! -L "$HOME/.config/remote" ]]
run apply --component asset
cmp "$root/expected" "$HOME/.config/remote"
run apply --component asset
cmp "$root/expected" "$HOME/.config/remote"
[[ "$(wc -l < "$CURL_FIXTURE_COUNT" | tr -d ' ')" == 2 ]]
