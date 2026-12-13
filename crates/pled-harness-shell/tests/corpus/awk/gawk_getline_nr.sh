# awk: "cmd" | getline leaves NR alone in GNU awk (POSIX counts it): the reference is GNU awk.
printf 'a\nb\n' > f
awk '{cmd = "echo X" $1; cmd | getline v; print $1, v, NR, FNR}' f
awk 'BEGIN{"echo hi" | getline; print NR, FNR, NF}'
