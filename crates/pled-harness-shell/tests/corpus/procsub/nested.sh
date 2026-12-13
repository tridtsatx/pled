# Process substitution inside a pipeline and inside another.
sort <(printf 'b\na\n') | head -n 1
cat <(cat <(echo inner))
