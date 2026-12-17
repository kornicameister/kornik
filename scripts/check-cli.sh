#!/usr/bin/env bash
set -euo pipefail
# Resolve REPO root without changing cwd
REPO_ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)
# Normalize TMPDIR
TMPDIR=$(cd "${TMPDIR:-/tmp}" && pwd -P)
export TMPDIR
# Preserve HOME
# Run fixtures with absolute paths
bash "$REPO_ROOT/tests/manager.sh" "$1"
bash "$REPO_ROOT/tests/layers.sh" "$1"
bash "$REPO_ROOT/tests/native_profile.sh" "$1"
bash "$REPO_ROOT/tests/tools.sh" "$1"
bash "$REPO_ROOT/tests/git_sources.sh" "$1"
bash "$REPO_ROOT/tests/component_sources.sh" "$1"
bash "$REPO_ROOT/tests/terminal.sh" "$1"
# Bootstrap
bash "$REPO_ROOT/tests/bootstrap.sh" "$REPO_ROOT/install.sh" "$1"
# Formula generation
bash "$REPO_ROOT/tests/formula.sh" "$REPO_ROOT/scripts/generate-formula.sh"
