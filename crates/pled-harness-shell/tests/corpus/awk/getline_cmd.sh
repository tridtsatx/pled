# awk: "cmd" | getline [var] and what getline changes.
printf 'a b\nc d\n' > f
awk 'BEGIN{while (("cat f" | getline line) > 0) n++; print n, line; print close("cat f")}'
awk 'BEGIN{"echo x y z" | getline; print NF, $2, $0}'
awk 'BEGIN{"echo one" | getline a; "echo one" | getline b; print "[" a "][" b "]"}'
awk 'BEGIN{"echo 1; echo 2" | getline x; "echo 1; echo 2" | getline y; close("echo 1; echo 2"); "echo 1; echo 2" | getline z; print x, y, z}'
awk 'BEGIN{r = ("nonexistent_cmd_zz 2>/dev/null" | getline x); print r, "[" x "]"}'
awk 'BEGIN{cmd = "echo " "joined"; cmd | getline v; print v}'
awk '{cmd = "echo X" $1; cmd | getline v; print $1, v}' f
awk 'BEGIN{"echo 5" | getline n; print n + 1, (n == 5)}'
awk 'BEGIN{"printf \"l1\\nl2\\n\"" | getline; print; getline x < "f"; print x}'
awk 'BEGIN{while (("sort f" | getline) > 0) print $2}'
# Without a variable getline sets $0, NF; with `getline var` the main input's NR, FNR advance.
printf '1\n2\n3\n' > n
awk 'NR==1{getline v; print "v=" v, NR, FNR} END{print NR}' n
awk 'NR==1{getline; print $0, NR} END{print NR}' n
awk 'BEGIN{getline x < "n"; getline y < "n"; print x, y, NR}'
awk '{getline x < "n"; print $0, x, NR}' f
