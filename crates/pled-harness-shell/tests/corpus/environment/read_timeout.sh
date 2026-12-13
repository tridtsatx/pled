# Report 4.8: read -t works (no poll-based timeout error).
echo hi | { read -t 1 x; echo "[$x]"; }
read -t 1 y < /dev/null; echo "rc=$?"
