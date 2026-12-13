# Report 4.3: the usual `while read < <(...)` keeps variables.
n=0
while read -r l; do echo "got $l"; n=$((n+1)); done < <(printf 'a\nb\n')
echo "n=$n"
