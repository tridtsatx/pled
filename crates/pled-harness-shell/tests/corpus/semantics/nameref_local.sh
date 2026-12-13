# Report 4.6: local -n inside a function writes through the reference.
set_it() { local -n ref=$1; ref=changed; }
v=orig; set_it v; echo "$v"
arr=(1 2); add() { local -n a=$1; a+=(3); }; add arr; echo "${arr[*]}"
