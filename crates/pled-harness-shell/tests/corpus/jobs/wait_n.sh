# Report 4.2: wait -n returns the status of the first job to finish.
(sleep 0.5; exit 4) &
(exit 2) &
wait -n; echo "first=$?"
wait; echo "all=$?"
