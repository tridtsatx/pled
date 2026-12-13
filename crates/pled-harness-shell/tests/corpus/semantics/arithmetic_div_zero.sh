# Report 2.5: division by zero is an error, exit status 1.
echo $((1/0)) 2>/dev/null
echo "rc=$?"
