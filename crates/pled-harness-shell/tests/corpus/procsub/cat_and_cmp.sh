# Report 4.3: input substitution as a file operand.
cat <(echo from-procsub)
cmp <(echo same) <(echo same); echo "rc=$?"
comm -12 <(printf 'a\nb\n') <(printf 'b\nc\n')
