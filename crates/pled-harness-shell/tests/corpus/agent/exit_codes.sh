# Report 3: exit status of the last command; 127 when the command is missing.
true; echo "rc=$?"
false; echo "rc=$?"
( exit 42 ); echo "rc=$?"
nosuch_cmd_zz 2>/dev/null; echo "rc=$?"
