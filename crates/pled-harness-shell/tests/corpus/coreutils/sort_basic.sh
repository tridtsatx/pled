# Report 5.5: sort -n -r -u -t -k.
printf '10\n9\n100\n9\n' | sort -n
printf '10\n9\n100\n9\n' | sort -nr
printf '10\n9\n100\n9\n' | sort -nu
printf 'b:2\na:3\nc:1\n' | sort -t: -k2 -n
printf 'b\nA\na\nB\n' | LC_ALL=C sort
