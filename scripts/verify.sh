#!/usr/bin/env bash
# Verification gate (adapted from ECC's plan->test->implement->review->verify loop).
# Run before every commit: clippy -D warnings and the full test suite, for BOTH
# feature sets (shipping and internal fallback), because the two builds diverge in pages.rs.
# Usage: bash scripts/verify.sh [--test-only|--clippy-only]
set -euo pipefail
cd "$(dirname "$0")/.."

MSVC="/c/Program Files (x86)/Microsoft Visual Studio/2022/BuildTools/VC/Tools/MSVC/14.44.35207"
export PATH="$MSVC/bin/Hostx64/x64:$PATH"
export LIB="C:\\Program Files (x86)\\Microsoft Visual Studio\\2022\\BuildTools\\VC\\Tools\\MSVC\\14.44.35207\\lib\\x64;C:\\Program Files (x86)\\Windows Kits\\10\\Lib\\10.0.26100.0\\ucrt\\x64;C:\\Program Files (x86)\\Windows Kits\\10\\Lib\\10.0.26100.0\\um\\x64"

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
