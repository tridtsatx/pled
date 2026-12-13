# Report 5.5: head/tail with -n, -n -1, +N.
seq 1 5 > f
head -n 2 f
head -n -1 f
tail -n 2 f
tail -n +4 f
