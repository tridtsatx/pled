# Report 2.9: set -e, also inside $( ), functions and loops.
# status: 1
set -e
f() { false; echo "not reached in f"; }
( f; echo "not reached" ); echo "sub rc=$?"
x=$(false; echo no); echo "x=[$x]"
for i in 1 2; do echo $i; false; echo never; done
echo not-reached
