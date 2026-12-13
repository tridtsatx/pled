# A syntax error exits 2; bash -c parses and runs command by command, so earlier lines have run.
# status: 2
echo before
if then fi
echo after
