# Report 2.11: > >> < 2>&1 |& exec 3>&1.
echo one > f; echo two >> f; cat < f
{ echo out; echo err >&2; } 2>&1 | sort
{ echo out2; echo err2 >&2; } |& sort
exec 3>&1; echo fd3 >&3; exec 3>&-
echo x >&9 2>/dev/null; echo "rc=$?"
echo hidden 2>/dev/null >/dev/null; echo ok
