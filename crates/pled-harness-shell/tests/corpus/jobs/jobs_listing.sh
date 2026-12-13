# Report 4.2: jobs prints the table in bash's format.
sleep 1 &
jobs
kill %1 2>/dev/null
wait 2>/dev/null
