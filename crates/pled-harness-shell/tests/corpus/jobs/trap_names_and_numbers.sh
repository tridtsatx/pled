# Report 4.1: SIGINT, 2 and INT name the same trap.
trap 'echo by-name' SIGTERM
kill -TERM $$
trap 'echo by-number' 15
kill -15 $$
trap -p TERM
trap - TERM
trap -p TERM
echo end
