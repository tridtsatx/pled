# Report 2.10: EXIT, ERR, DEBUG, RETURN, 0.
trap 'echo exit-trap' EXIT
trap 'echo err-trap' ERR
false
trap - ERR
trap -p EXIT
trap 'echo dbg' DEBUG
echo a
trap - DEBUG
set -T
f() { :; }
trap 'echo ret' RETURN
f
trap - RETURN
trap 'echo zero' 0
