# Report 4.4: `select` must at least parse (stdin is empty, the loop ends at once).
select x in a b; do echo "picked $x"; done 2>/dev/null
echo done
