# Report 3: cd failures are reported the bash way, status 1.
cd /nonexistent_zz 2>&1; echo "rc=$?"
touch f; cd f 2>&1; echo "rc=$?"
