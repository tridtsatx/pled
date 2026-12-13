#!/usr/bin/env bash
# Trains (or smoke-tests) one pled binary on the offline PGO scenario:
#
#   scripts/pgo/train.sh [options] BINARY      options: see `train.py --help`
#   LLVM_PROFILE_FILE=/path/%p-%m.profraw scripts/pgo/train.sh target/.../pled   # instrumented build
#
# Every pled process runs in a bwrap sandbox (sandbox.py; needs /usr/bin/bwrap). Inside another
# bwrap (an agent harness) a fresh /proc is refused: add --shared-proc (replay only), see train.py --help.
#
# Private scenarios: scripts/pgo/fixtures-private/ (gitignored; made from real sessions by
# convert_sessions.py) is picked up when present and skipped when not; --no-private leaves it out.
#
# Record the fixtures from a real endpoint, once (details in mock_server.py):
#   PGO_UPSTREAM_URL=https://host/v1 PGO_UPSTREAM_KEY=... PGO_UPSTREAM_MODEL=... \
#     scripts/pgo/train.sh --record BINARY      (PGO_RECORD_MAX_STEPS=12 model requests per prompt)
set -euo pipefail
exec python3 "$(dirname "${BASH_SOURCE[0]}")/train.py" "$@"
