# Report 4.1: kill -0 probes for existence.
sleep 30 &
pid=$!
kill -0 "$pid"; echo "alive rc=$?"
kill "$pid"; wait "$pid" 2>/dev/null
kill -0 "$pid" 2>/dev/null; echo "gone rc=$?"
