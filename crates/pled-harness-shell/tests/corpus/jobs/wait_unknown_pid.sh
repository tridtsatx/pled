# Report 4.2: waiting for a pid that is not a child is status 127.
wait 999999 2>/dev/null; echo "rc=$?"
