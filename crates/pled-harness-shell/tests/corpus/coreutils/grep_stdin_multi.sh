# grep over stdin and several files names the file.
echo one > a; echo one > b
grep one a b
echo one | grep -H one
cat a | grep -c one
