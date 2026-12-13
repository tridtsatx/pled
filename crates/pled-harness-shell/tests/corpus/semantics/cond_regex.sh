# Report 2.8: =~ with BASH_REMATCH, negation.
[[ abc123 =~ ^([a-z]+)([0-9]+)$ ]] && echo "${BASH_REMATCH[1]} ${BASH_REMATCH[2]}"
[[ ! abc =~ ^x ]] && echo nomatch
[[ x =~ ^y ]] || echo "rc=$?"
