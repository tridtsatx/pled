# Report 2.4: indexed, sparse and associative arrays, read -ra, mapfile.
a=(x y z); a+=(4); echo "${a[@]}"
slice=("${a[@]:1}"); echo "${#slice[@]} ${slice[0]}"
unset 'a[1]'; echo "${!a[@]}"
declare -A m=([k]=v [j]=w)
for k in $(printf '%s\n' "${!m[@]}" | sort); do echo "$k=${m[$k]}"; done
IFS=' ' read -ra parts <<< "one two three"; echo "${#parts[@]} ${parts[2]}"
printf 'l1\nl2\n' | { mapfile -t lines; echo "${#lines[@]} ${lines[1]}"; }
mapfile -d: -t f <<< "a:b:c"; echo "${f[1]}"
ar=(1 2); declare -p ar
