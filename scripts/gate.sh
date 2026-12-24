#!/bin/sh
# Everything a change must pass. CI runs the same script.
set -eu
cd "$(dirname "$0")/.."
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
python3 -I eval/check.py
python3 -I site/build.py --check
# The core must stay generic (ADR 0001).
if grep -rniE 'pscat|postscript|paintkit' crates/nosewise-core/src crates/nosewise-store/src crates/nosewise-embed/src crates/nosewise/src crates/nosewise-pkg; then
    echo "source-specific name in a generic crate" >&2
    exit 1
fi
