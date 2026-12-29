#!/usr/bin/env bash
# scripts/install.sh stopped by that step failing at each of its changing steps, then run again or uninstalled (docs/specs/install.md section 7). A
# suite of its own, so that the three ways run side by side; the rig is that of test-install.sh.
set -euo pipefail
. "$(dirname "$0")/test-install-lib.sh"
. "$(dirname "$0")/test-install-stop-loops.sh"
commit stops; build stops
stops fail
finish
