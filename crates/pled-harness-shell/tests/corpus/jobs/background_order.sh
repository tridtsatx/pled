# Report 4.2: a background job does not block the foreground; both finish.
{ sleep 0.2; echo late; } &
echo early
wait
