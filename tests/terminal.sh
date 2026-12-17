#!/usr/bin/env bash
set -euo pipefail

kornik="${1:?pass the path to Kornik}"
root="$(mktemp -d)"
trap 'rm -rf "$root"' EXIT
unset NO_COLOR
export HOME="$root/home"
mkdir "$HOME"
cat > "$root/kornik.toml" <<'TOML'
[[components]]
name = "sample"
apply = [["sh", "-c", "printf 'working\n'"]]

[[components]]
name = "broken"
apply = [["sh", "-c", "exit 9"]]
TOML

TERM=xterm-256color script -q "$root/terminal" "$kornik" --repo "$root" apply --component sample >/dev/null
grep -F $'\033[1;36m◆ Apply\033[0m' "$root/terminal"
grep -F '0/1  sample' "$root/terminal"
grep -F $'\033[1;32m✓ Apply\033[0m' "$root/terminal"
grep -F '1/1  Done' "$root/terminal"

TERM=xterm-256color NO_COLOR=1 script -q "$root/no-color" "$kornik" --repo "$root" apply --component sample >/dev/null
grep -F '✓ Apply' "$root/no-color"
if grep -Fq $'\033[' "$root/no-color"; then exit 1; fi

TERM=dumb script -q "$root/dumb" "$kornik" --repo "$root" apply --component sample >/dev/null
TERM=xterm-256color "$kornik" --repo "$root" apply --component sample > "$root/redirected" 2>&1
if grep -Eq '◆|✓|━|─' "$root/dumb" "$root/redirected"; then exit 1; fi

TERM=xterm-256color script -q "$root/failure" "$kornik" --repo "$root" apply --component broken >/dev/null || true
grep -F '✖ kornik:' "$root/failure"
if grep -Fq 'Done' "$root/failure"; then exit 1; fi
