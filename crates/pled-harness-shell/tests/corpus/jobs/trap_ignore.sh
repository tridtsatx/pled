# Report 4.1: an ignored signal does not stop the shell.
trap '' TERM
trap -p TERM
kill -TERM $$
echo survived
