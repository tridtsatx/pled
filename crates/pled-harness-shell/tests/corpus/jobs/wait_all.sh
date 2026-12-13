# Report 4.2: bare wait waits for every job.
{ sleep 0.2; echo one; } &
{ sleep 0.1; echo two; } &
wait
echo done
