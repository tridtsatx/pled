# Report 4.1: kill -s NAME, -NAME, -SIGNAME, -NUM and %job.
for form in "-s TERM" "-TERM" "-SIGTERM" "-15" "-s SIGTERM"; do
  sleep 30 &
  pid=$!
  kill $form "$pid"
  wait "$pid" 2>/dev/null; echo "$form rc=$?"
done
sleep 30 &
kill %1
wait 2>/dev/null; echo "job rc=$?"
