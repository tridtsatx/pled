# Report 4.1: an INT trap.
trap 'echo got-int' INT
kill -INT $$
echo after
