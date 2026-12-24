#!/usr/bin/env bash
# The Plasma widget's checks that need no Plasma: the orb's drawing rules under node (the Rust text checks of the QML files are
# crates/kagentd/tests/plasmoid_files.rs). Prints "N/N checks" for the gate.
set -euo pipefail
cd "$(dirname "$0")/.."
node scripts/test-plasmoid-orb.mjs
