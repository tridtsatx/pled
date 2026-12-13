# awk: if/else, for, while, next, exit.
printf '1\n2\n3\n4\n' > n
awk '{if ($1 % 2) print "odd", $1; else print "even", $1}' n
awk '$1 == 2 {next} {print}' n
awk 'BEGIN{for (i=0;i<3;i++) printf "%d ", i; print ""}'
awk 'BEGIN{i=0; while (i<3) i++; print i}'
awk 'NR==2{exit} {print}' n
