# Report 7: an unknown option exits 2 (grep) and says so.
echo x | grep --no-such-option-zz x >/dev/null 2>&1; echo "rc=$?"
echo x | grep -E 'x' >/dev/null; echo "rc=$?"
