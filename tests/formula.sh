#!/usr/bin/env bash
set -euo pipefail

generator="${1:?pass the formula generator path}"
root="$(mktemp -d)"
trap 'rm -rf "$root"' EXIT
arm=kornik-aarch64-apple-darwin
intel=kornik-x86_64-apple-darwin
printf 'synthetic Apple Silicon asset\n' > "$root/$arm"
printf 'synthetic Intel asset\n' > "$root/$intel"
(cd "$root" && shasum -a 256 "$arm" > "$arm.sha256" && shasum -a 256 "$intel" > "$intel.sha256")
mkdir "$root/Formula"
formula="$root/Formula/kornik.rb"
bash "$generator" v0.1.0 "$root" > "$formula"
ruby -c "$formula"
grep -F "v0.1.0/$arm" "$formula"
grep -F "v0.1.0/$intel" "$formula"
for asset in "$arm" "$intel"; do
    grep -Fx "    sha256 \"$(cut -d ' ' -f 1 "$root/$asset.sha256")\"" "$formula"
done

printf 'invalid digest\n' > "$root/$intel.sha256"
if bash "$generator" v0.1.0 "$root" > "$root/rejected.rb"; then
    echo 'A bad SHA-256 must stop generation' >&2
    exit 1
fi
[[ ! -s "$root/rejected.rb" ]]

mv "$root/$intel.sha256" "$root/intel.invalid"
if bash "$generator" v0.1.0 "$root" > "$root/rejected.rb"; then
    echo 'A missing checksum must stop generation' >&2
    exit 1
fi
[[ ! -s "$root/rejected.rb" ]]

(cd "$root" && shasum -a 256 "$intel" > "$intel.sha256")
printf 'extra entry\n' >> "$root/$intel.sha256"
if bash "$generator" v0.1.0 "$root" > "$root/rejected.rb"; then
    echo 'An ambiguous checksum manifest must stop generation' >&2
    exit 1
fi
[[ ! -s "$root/rejected.rb" ]]

(cd "$root" && shasum -a 256 "$intel" > "$intel.sha256")
printf 'changed payload\n' >> "$root/$intel"
if bash "$generator" v0.1.0 "$root" > "$root/rejected.rb"; then
    echo 'A corrupted release asset must stop generation' >&2
    exit 1
fi
[[ ! -s "$root/rejected.rb" ]]

rm "$root/$intel"
if bash "$generator" v0.1.0 "$root" > "$root/rejected.rb"; then
    echo 'A missing release asset must stop generation' >&2
    exit 1
fi
[[ ! -s "$root/rejected.rb" ]]
