# Report 3: an unknown command exits 127.
# status: 127
nosuchcmd_zz 2>/dev/null; echo "rc=$?"
nosuchcmd_zz 2>&1
