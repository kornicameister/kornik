#!/usr/bin/env bash
set -euo pipefail
# Resolve REPO root
REPO_ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)
cd "$REPO_ROOT"
# Target directory handling
if [[ -z "${CARGO_TARGET_DIR:-}" ]]; then
  TARGET_DIR="$REPO_ROOT/target"
else
  TARGET_DIR="$CARGO_TARGET_DIR"
fi
# Make absolute if relative
case "$TARGET_DIR" in
  /*) ;; # already absolute
  *) TARGET_DIR="$REPO_ROOT/$TARGET_DIR"
esac
# Run cargo checks
asdf exec cargo fmt --all --check
asdf exec cargo clippy --workspace --locked --all-targets -- -D warnings
asdf exec cargo test --workspace --locked
asdf exec cargo build --release --locked --target-dir "$TARGET_DIR"
# Run CLI checks
bash "$REPO_ROOT/scripts/check-cli.sh" "$TARGET_DIR/release/kornik"
# Run distribution tests
bash "$REPO_ROOT/tests/distribution.sh"
