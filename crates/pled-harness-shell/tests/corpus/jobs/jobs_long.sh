# Report 4.2: jobs -l adds the pid; jobs -p lists pids only.
sleep 1 &
pid=$!
jobs -l | awk '{print $1, $3}'
[ "$(jobs -p)" = "$pid" ] && echo same-pid
kill $pid; wait $pid 2>/dev/null || true
