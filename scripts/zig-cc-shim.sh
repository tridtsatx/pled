#!/usr/bin/env bash
# Stands in for `zig` under cargo-zigbuild (CARGO_ZIGBUILD_ZIG_PATH, set by scripts/release.sh).
# HACK: rustc links an instrumented build (-C profile-generate) with a separate
# `-u __llvm_profile_runtime` operand; `zig cc` does not take a separate `-u <sym>` and reads the
# symbol as an input file ("unrecognized file extension"). The joined `-Wl,-u,<sym>` form is
# accepted, so cc/c++ invocations get that; everything else passes through untouched.
# Remove once `zig cc` accepts `-u <sym>` (check: `zig cc -u foo x.c`) or cargo-zigbuild rewrites it.
set -euo pipefail
real="${PLED_REAL_ZIG:?PLED_REAL_ZIG must name the real zig binary}"
# Debugging aid: PLED_ZIG_SHIM_LOG=/path appends each invocation (first args) there.
if [ -n "${PLED_ZIG_SHIM_LOG:-}" ]; then
    printf '%s\n' "$(printf '%q ' "${@:1:12}")" >>"$PLED_ZIG_SHIM_LOG"
fi
case "${1:-}" in
    cc|c++) ;;
    *) exec "$real" "$@" ;;
esac
args=("$1")
shift
while [ $# -gt 0 ]; do
    if [ "$1" = "-u" ] && [ $# -ge 2 ]; then
        args+=("-Wl,-u,$2")
        shift 2
    else
        args+=("$1")
        shift
    fi
done
exec "$real" "${args[@]}"
