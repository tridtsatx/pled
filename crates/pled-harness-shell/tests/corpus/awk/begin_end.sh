# awk: BEGIN, END, sums.
printf '1\n2\n3\n' > n
awk 'BEGIN{print "start"} {s+=$1} END{print "sum", s, NR}' n
awk 'END{print $0}' n
