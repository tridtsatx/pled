# Report 3: stdin is empty, not a terminal or a hang.
cat; echo "cat rc=$?"
read x; echo "read rc=$? [$x]"
