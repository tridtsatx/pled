# Report 1: LINENO, RANDOM, SECONDS, BASHPID, PIPESTATUS.
echo "$LINENO"
echo "$LINENO"
[ "$RANDOM" -ge 0 ] && [ "$RANDOM" -lt 32768 ] && echo random
[ "$SECONDS" -lt 5 ] && echo seconds
[ "$BASHPID" -gt 0 ] && echo bashpid
true | false | true
echo "${PIPESTATUS[*]}"
