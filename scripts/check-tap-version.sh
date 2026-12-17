#!/usr/bin/env bash
set -euo pipefail

main_formula="${1:?pass the path to the formula from main}"
proposed_formula="${2:?pass the path to the proposed formula}"

version() {
    local formula="$1" value
    value="$(awk -F '"' '/^  version / {print $2}' "$formula")"
    if [[ ! "$value" =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]]; then
        printf 'Invalid Kornik version in %s\n' "$formula" >&2
        return 1
    fi
    printf '%s\n' "$value"
}

if [[ ! -f "$proposed_formula" ]]; then
    echo 'The Kornik tap formula is missing from the proposed change.' >&2
    exit 1
fi
proposed="$(version "$proposed_formula")"
[[ -f "$main_formula" ]] || exit 0
main="$(version "$main_formula")"

if [[ "$main" == "$proposed" ]]; then
    cmp -s "$main_formula" "$proposed_formula" && exit 0
    printf 'The formula for Kornik %s differs from the one on main.\n' "$main" >&2
    exit 1
fi

newest="$(printf '%s\n' "$main" "$proposed" | LC_ALL=C sort -V | tail -n 1)"
if [[ "$newest" != "$proposed" ]]; then
    printf 'The tap already tracks Kornik %s. Refusing to promote older version %s.\n' "$main" "$proposed" >&2
    exit 1
fi
