#!/bin/sh
# Auditor rerun: cargo test --locked (expect 18 passed, 0 failed) plus
# a clean wasm rebuild checked against the shipped artifact pin.
# Uses the job-local toolchain from scripts/bootstrap-toolchain.sh when
# present, otherwise cargo from PATH. Exits nonzero on any mismatch.
set -eu

EXPECTED_TESTS_PASSED=18
EXPECTED_WASM_BYTES=20562
EXPECTED_WASM_SHA256="86a09a809b7fd10bbb5b577bc64e9112b2d30ddea5c3407c4cf0855dd2f88dce"
EXPECTED_CARGO_VERSION="1.101.0"

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
REPO_DIR=$(dirname -- "$SCRIPT_DIR")
TOOLCHAIN_DIR=${TOOLCHAIN_DIR:-"$REPO_DIR/.toolchain"}
if [ -x "$TOOLCHAIN_DIR/cargo/bin/cargo" ]; then
    export RUSTUP_HOME="$TOOLCHAIN_DIR/rustup"
    export CARGO_HOME="$TOOLCHAIN_DIR/cargo"
    PATH="$CARGO_HOME/bin:$PATH"; export PATH
fi
command -v cargo >/dev/null 2>&1 || {
    echo "error: cargo not found; run scripts/bootstrap-toolchain.sh first" >&2
    exit 1
}
cargo --version
rustc --version
cargo --version | grep -q "^cargo $EXPECTED_CARGO_VERSION " || {
    echo "error: cargo version does not match pin $EXPECTED_CARGO_VERSION" >&2
    exit 1
}

cd "$REPO_DIR/orbit-escrow"
LOG=$(mktemp)
trap 'rm -f "$LOG"' EXIT
cargo test --locked 2>&1 | tee "$LOG"
PASSED=$(grep -o 'test result: ok\. [0-9]* passed' "$LOG" \
    | awk '{s += $4} END {print s + 0}')
FAILED=$(grep -o '[0-9]* failed' "$LOG" \
    | awk '{s += $1} END {print s + 0}')
echo "tests: $PASSED passed, $FAILED failed (expected $EXPECTED_TESTS_PASSED passed, 0 failed)"
[ "$PASSED" -eq "$EXPECTED_TESTS_PASSED" ] && [ "$FAILED" -eq 0 ] || {
    echo "error: test count mismatch" >&2; exit 1
}

cargo clean
# Panic-location strings embed the registry path under CARGO_HOME, so a
# job-local toolchain otherwise rebuilds a larger wasm than the shipped
# pin. Remap CARGO_HOME to the canonical path the shipped artifact was
# built under; this normalizes only embedded path strings.
EFFECTIVE_CARGO_HOME=${CARGO_HOME:-"$HOME/.cargo"}
RUSTFLAGS="--remap-path-prefix=$EFFECTIVE_CARGO_HOME=/home/ash/.cargo" \
    cargo build --locked --release --target wasm32v1-none
WASM="target/wasm32v1-none/release/orbit_escrow.wasm"
BYTES=$(wc -c < "$WASM" | tr -d ' ')
SHA=$(sha256sum "$WASM" | awk '{print $1}')
echo "wasm: $BYTES bytes sha256 $SHA"
echo "expected: $EXPECTED_WASM_BYTES bytes sha256 $EXPECTED_WASM_SHA256"
[ "$BYTES" -eq "$EXPECTED_WASM_BYTES" ] && [ "$SHA" = "$EXPECTED_WASM_SHA256" ] || {
    echo "error: wasm mismatch" >&2; exit 1
}
echo "VERIFY PASS: $PASSED/$EXPECTED_TESTS_PASSED tests, wasm pin matched"
