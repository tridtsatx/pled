# Report 4.3: mapfile from a substitution.
mapfile -t arr < <(printf 'x\ny\nz\n')
echo "${#arr[@]} ${arr[2]}"
read -r first < <(echo hi); echo "$first"
