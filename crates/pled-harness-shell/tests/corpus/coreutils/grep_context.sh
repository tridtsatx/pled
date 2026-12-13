# Report 5.2: -A -B -C.
seq 1 9 > f
grep -A1 5 f
grep -B2 5 f
grep -C1 5 f
grep -n -C1 '[39]' f
