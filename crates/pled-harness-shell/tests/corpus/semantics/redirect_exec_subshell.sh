# Report 2.11: exec >file inside a subshell lasts to its end.
( exec >f; echo in-file; echo also-in-file )
echo after
cat f
