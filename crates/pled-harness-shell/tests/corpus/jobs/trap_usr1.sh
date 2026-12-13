# Report 4.1: a user signal trap. Every OS: kill to the shell itself reaches its traps (a Windows process cannot get USR1).
trap 'echo got-usr1' USR1
kill -USR1 $$
echo after
