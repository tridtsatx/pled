# awk: getline from a file and from a command.
printf 'l1\nl2\n' > f
awk 'BEGIN{while ((getline line < "f") > 0) print "got", line}'
awk 'BEGIN{"echo from-cmd" | getline x; print x}'
