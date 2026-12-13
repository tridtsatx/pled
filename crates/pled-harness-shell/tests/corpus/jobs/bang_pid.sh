# Report 4.2: $! is the background process id.
sleep 0.1 &
pid=$!
[ -n "$pid" ] && [ "$pid" -gt 0 ] && echo has-pid
wait "$pid"; echo "rc=$?"
