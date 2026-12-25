#!/usr/bin/env bash
# The CI checks, locally. Exits non-zero on the first failure.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo fmt --all --check
RUSTFLAGS="-D warnings" cargo clippy --workspace --all-targets --quiet
# gemm-f16 (burn's) builds without optimization only with fp16 switched on.
if grep -q asimdhp /proc/cpuinfo 2>/dev/null; then export RUSTFLAGS="-C target-feature=+fp16"; fi
cargo test --workspace --quiet
echo "check: ok"
