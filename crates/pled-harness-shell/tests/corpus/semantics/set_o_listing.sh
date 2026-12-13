# Report 2.9: `set -o` and `shopt` print the option lists in bash's format.
set -o | grep -E '^(errexit|noglob|pipefail)' | tr -s ' \t' ' '
shopt | grep -E '^(extglob|nullglob|globstar)' | tr -s ' \t' ' '
