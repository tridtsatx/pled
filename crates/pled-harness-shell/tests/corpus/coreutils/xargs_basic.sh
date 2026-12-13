# Report 5.5: xargs -n1, default echo, -n2.
printf 'a b c\n' | xargs -n1 echo item
printf '1 2 3 4\n' | xargs -n2 echo
printf 'x\ny\n' | xargs echo
