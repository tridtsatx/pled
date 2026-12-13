# Report 4.1: a HUP trap.
trap 'echo got-hup' HUP
kill -HUP $$
echo after
