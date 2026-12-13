# Report 2.6: local, return, recursion, FUNCNAME, declare -g.
f() { local x=1; echo "in $x"; return 3; }
f; echo "rc=$?"
unset x
fact() { local n=$1; if (( n <= 1 )); then echo 1; else echo $(( n * $(fact $((n-1))) )); fi; }
fact 5
a() { b; }; b() { echo "${FUNCNAME[*]}"; }; a
g() { declare -g G=set; }; g; echo "$G"
h() { return; }; true; h; echo "rc=$?"
