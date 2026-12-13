# Report 2.5: arithmetic expansion, bases, operators.
echo $((1+2*3)) $((16#ff)) $((2#1010)) $((010))
echo $((1 ? 5 : 6)) $((1, 2)) $((2**10))
i=5; echo $((i++)) $i $((++i))
let n=3+4; echo $n
for ((i=0;i<3;i++)); do printf '%s ' $i; done; echo
n=0; while (( n < 2 )); do n=$((n+1)); done; echo $n
x=abc; echo $((x+1))
