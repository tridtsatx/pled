# Report 2.7: if/elif/else, loops, until, &&/|| precedence, break/continue.
x=2
if [ $x = 1 ]; then echo one; elif [ $x = 2 ]; then echo two; else echo other; fi
for i in 1 2 3; do [ $i = 2 ] && continue; echo $i; done
n=0; until [ $n = 2 ]; do n=$((n+1)); done; echo $n
true || echo skipped && echo reached
false && echo no || echo fallback
for i in 1 2 3; do for j in a b; do [ $j = b ] && break; echo $i$j; done; done
printf 'a\nb\n' | while read -r l; do echo "got $l"; done
