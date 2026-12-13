# Report 2.9: failglob makes an unmatched glob an error.
shopt -s failglob
echo *.zzz 2>/dev/null
echo "rc=$?"
