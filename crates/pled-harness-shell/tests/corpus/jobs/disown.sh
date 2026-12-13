# Report 4.2: disown removes the job from the table without killing it.
sleep 5 &
pid=$!
disown "$pid"; echo "rc=$?"
jobs | wc -l
kill $pid
