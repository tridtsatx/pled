# Report 2.9: set -C refuses to overwrite.
set -C
echo one > f
echo two > f 2>/dev/null; echo "rc=$?"
echo three >| f
cat f
