# Report 1, 4.7: /dev/null is a real file for tests and readers, not only a redirect target.
# status: 0
[ -e /dev/null ] && echo exists
cat /dev/null; echo "cat rc=$?"
echo gone > /dev/null; echo "write rc=$?"
wc -c < /dev/null
