#!/bin/sh
# Pinned, job-local Rust toolchain bootstrap for auditor rerun.
# Installs ONLY under ${TOOLCHAIN_DIR:-<repo>/.toolchain}; no system
# mutation, no PATH/profile changes (--no-modify-path).
# Pins: rustup 1.29.4 (sha256 below, from the official
# rustup-init.sha256 for that archive), toolchain 1.101.0
# (cargo 1.101.0 / rustc 1.101.0), target wasm32v1-none.
# Idempotent: a matching existing install is verified and reused.
set -eu

RUSTUP_VERSION="1.29.4"
RUSTUP_INIT_SHA256="dd881cd289f588cae10e098b675fe77e2dc66cba7246a2ef2381f33a0f363c13"
TOOLCHAIN="1.101.0"
TARGET="wasm32v1-none"
HOST="x86_64-unknown-linux-gnu"

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
REPO_DIR=$(dirname -- "$SCRIPT_DIR")
TOOLCHAIN_DIR=${TOOLCHAIN_DIR:-"$REPO_DIR/.toolchain"}
export RUSTUP_HOME="$TOOLCHAIN_DIR/rustup"
export CARGO_HOME="$TOOLCHAIN_DIR/cargo"
CARGO="$CARGO_HOME/bin/cargo"
RUSTC="$CARGO_HOME/bin/rustc"
RUSTUP="$CARGO_HOME/bin/rustup"

verify() {
    [ -x "$CARGO" ] && [ -x "$RUSTC" ] && [ -x "$RUSTUP" ] || return 1
    "$CARGO" --version | grep -q "^cargo $TOOLCHAIN " || return 1
    "$RUSTC" --version | grep -q "^rustc $TOOLCHAIN " || return 1
    "$RUSTUP" target list --installed --toolchain "$TOOLCHAIN" \
        | grep -qx "$TARGET" || return 1
}

if verify; then
    echo "toolchain already installed and verified: $TOOLCHAIN ($TARGET)"
    "$CARGO" --version; "$RUSTC" --version
    exit 0
fi

mkdir -p "$TOOLCHAIN_DIR"
TMP_INIT="$TOOLCHAIN_DIR/rustup-init"
URL="https://static.rust-lang.org/rustup/archive/$RUSTUP_VERSION/$HOST/rustup-init"
echo "downloading rustup $RUSTUP_VERSION from $URL"
if command -v curl >/dev/null 2>&1; then
    curl -fsSL -o "$TMP_INIT" "$URL"
elif command -v wget >/dev/null 2>&1; then
    wget -q -O "$TMP_INIT" "$URL"
else
    echo "error: curl or wget required" >&2; exit 1
fi
echo "$RUSTUP_INIT_SHA256  $TMP_INIT" | sha256sum -c -
chmod +x "$TMP_INIT"
"$TMP_INIT" -y --no-modify-path --profile minimal \
    --default-toolchain "$TOOLCHAIN" --target "$TARGET"
rm -f "$TMP_INIT"

verify || { echo "error: installed toolchain does not match pins" >&2; exit 1; }
echo "toolchain installed job-locally at $TOOLCHAIN_DIR"
"$CARGO" --version; "$RUSTC" --version
echo "use: export PATH=\"$CARGO_HOME/bin:\$PATH\""
