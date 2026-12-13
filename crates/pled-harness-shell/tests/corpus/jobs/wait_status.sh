# Report 4.2: wait PID returns that job's status.
(exit 3) &
wait $!; echo "rc=$?"
false &
wait $!; echo "rc=$?"
true &
wait $!; echo "rc=$?"
