# Traps are reset in a subshell; the parent's trap still fires.
trap 'echo parent-term' TERM
( kill -TERM $BASHPID; echo sub-survived ) ; echo "sub rc=$?"
kill -TERM $$
echo end
