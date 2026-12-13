# Report 5.5 (WP1): -L, -d, -0, -t.
printf 'a b\nc d\n' | xargs -L1 echo line
printf 'a,b,c' | xargs -d, -n1 echo
printf 'a\0b\0' | xargs -0 -n1 echo
printf 'a\n' | xargs -t echo run 2>&1
