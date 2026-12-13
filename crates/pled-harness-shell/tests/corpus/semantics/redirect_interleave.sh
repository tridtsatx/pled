# Report 2.11: stdout and stderr interleave in order on one stream.
exec 2>&1
echo 1; echo 2 >&2; echo 3; echo 4 >&2
