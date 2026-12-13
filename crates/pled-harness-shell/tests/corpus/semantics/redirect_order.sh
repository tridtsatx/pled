# Report 2.11: redirection order decides where stderr goes.
{ echo out; echo err >&2; } 2>&1 >f | sed 's/^/term: /'
echo "file: $(cat f)"
{ echo out; echo err >&2; } >g 2>&1
echo "both: $(sort g | tr '\n' ' ')"
