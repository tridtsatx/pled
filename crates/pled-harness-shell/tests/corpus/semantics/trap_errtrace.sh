# Report 2.10: set -E carries the ERR trap into functions.
set -E
trap 'echo "err in $FUNCNAME"' ERR
f() { false; }
f
true
