# Report 4.8: ulimit exists.
ulimit -t
ulimit -n >/dev/null; echo "rc=$?"
