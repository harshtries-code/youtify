#!/usr/bin/env bash
# Check the shipping player and the software fallback.
# From a Visual Studio developer shell: bash scripts/verify.sh [--test-only|--clippy-only]
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$PWD/vendor/mpv-dev-x86_64:$PATH"

MODE="${1:---all}"
if [ "$MODE" != "--test-only" ]; then
  echo "== clippy (default) =="
  cargo clippy --locked --all-targets -- -D warnings
  echo "== clippy (internal fallback) =="
  cargo clippy --locked --no-default-features --all-targets -- -D warnings
fi
if [ "$MODE" != "--clippy-only" ]; then
  echo "== test (default) =="
  cargo test --locked
  echo "== test (internal fallback) =="
  cargo test --locked --no-default-features
fi
echo "VERIFY OK"
