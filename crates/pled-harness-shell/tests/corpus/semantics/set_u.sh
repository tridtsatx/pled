# Report 2.9: set -u aborts on an unset variable.
# status: 127
set -u
echo "${DEFINITELY_UNSET_VAR_X}" 2>/dev/null
echo not-reached
