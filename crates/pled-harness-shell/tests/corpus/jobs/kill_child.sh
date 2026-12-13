# Report 4.1: kill ends a child; wait reports 128+15.
sleep 30 &
pid=$!
kill "$pid"
wait "$pid" 2>/dev/null; echo "rc=$?"
sleep 30 &
pid=$!
kill -9 "$pid"
wait "$pid" 2>/dev/null; echo "rc=$?"
