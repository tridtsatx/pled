# Report 5.5 (WP1): cmp.
echo same > a; echo same > b; echo diff > c
cmp a b; echo "rc=$?"
cmp -s a c; echo "rc=$?"
