# Report 2.7: exit status through nested subshells.
( ( exit 4 ) )
echo "rc=$?"
( exit 3 ) || echo "caught $?"
