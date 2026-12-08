#!/usr/bin/env bash
set -euo pipefail

[[ $# == 2 ]] || { echo 'Usage: generate-formula.sh vVERSION ASSET_DIRECTORY' >&2; exit 2; }
tag="$1"
assets="$2"
[[ "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "Invalid release tag: $tag" >&2; exit 2; }

checksum() {
    local asset="$1" digest manifest
    if [[ ! -f "$assets/$asset" || ! -f "$assets/$asset.sha256" ]]; then
        printf 'Missing release asset or checksum for %s\n' "$asset" >&2
        return 1
    fi
    manifest="$(awk -v asset="$asset" 'NR == 1 && NF == 2 && $2 == asset {digest = $1} END {if (NR == 1) print digest}' "$assets/$asset.sha256")"
    digest="$(shasum -a 256 < "$assets/$asset" | cut -d ' ' -f 1)"
    if [[ ! "$manifest" =~ ^[0-9a-f]{64}$ || "$manifest" != "$digest" ]]; then
        printf 'Checksum verification failed for %s\n' "$asset" >&2
        return 1
    fi
    printf '%s\n' "$digest"
}

arm_checksum="$(checksum kornik-aarch64-apple-darwin)"
intel_checksum="$(checksum kornik-x86_64-apple-darwin)"
base_url="https://github.com/kornicameister/kornik/releases/download/$tag"

cat <<RUBY
class Kornik < Formula
  desc "Personal dotfiles manager"
  homepage "https://github.com/kornicameister/kornik"
  version "${tag#v}"

  depends_on :macos

  on_arm do
    url "$base_url/kornik-aarch64-apple-darwin", using: :nounzip
    sha256 "$arm_checksum"
  end

  on_intel do
    url "$base_url/kornik-x86_64-apple-darwin", using: :nounzip
    sha256 "$intel_checksum"
  end

  def install
    architecture = Hardware::CPU.arm? ? "aarch64" : "x86_64"
    asset = "kornik-#{architecture}-apple-darwin"
    chmod 0755, asset
    bin.install asset => "kornik"
  end

  test do
    assert_equal "kornik #{version}", shell_output("#{bin}/kornik --version").strip
  end
end
RUBY
