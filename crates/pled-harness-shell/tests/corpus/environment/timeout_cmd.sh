# Report 4.8: `timeout` is GNU's, not timeout.exe.
timeout 1 sleep 5; echo "rc=$?"
timeout 5 echo fast; echo "rc=$?"
timeout 5 bash -c 'exit 7'; echo "rc=$?"
