#!/usr/bin/env bash
# Development sandbox: ttr with sample collections of harmless scripts. See README.md.
set -euo pipefail

SANDBOX_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SANDBOX_DIR/../.." && pwd)"
# The sandbox's data directory: TTR_DIR keeps ttr off your own.
STATE_DIR="$SANDBOX_DIR/.state"

usage() {
    cat <<USAGE
usage: dev/sandbox/sandbox.sh [run]   build ttr and start it on the sandbox collections
       dev/sandbox/sandbox.sh reset   put the samples back, losing changes made in ttr
USAGE
}

copy_samples() {
    mkdir -p "$STATE_DIR"
    rm -rf "$STATE_DIR/scripts" "$STATE_DIR/tasks"
    cp -R "$SANDBOX_DIR/scripts" "$STATE_DIR/scripts"
    cp "$SANDBOX_DIR/collections.toml" "$STATE_DIR/collections.toml"
}

case ${1:-run} in
run)
    [[ -f $STATE_DIR/collections.toml ]] || copy_samples
    cargo build --quiet --manifest-path "$ROOT_DIR/Cargo.toml"
    # From the sandbox, so tasks without a directory run here.
    cd "$SANDBOX_DIR"
    TTR_DIR="$STATE_DIR" exec "$ROOT_DIR/target/debug/ttr"
    ;;
reset)
    copy_samples
    echo "sample scripts and collections restored in $STATE_DIR"
    ;;
-h | --help | help) usage ;;
*)
    usage >&2
    exit 2
    ;;
esac
