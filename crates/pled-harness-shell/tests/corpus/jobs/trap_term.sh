# Report 4.1: a TERM trap runs when the signal arrives.
trap 'echo got-term' TERM
kill -TERM $$
echo after
