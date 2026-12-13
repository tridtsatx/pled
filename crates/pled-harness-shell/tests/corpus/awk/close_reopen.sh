# awk: a command stays open per command string until close(); close() returns its exit
# status (-1 when nothing was open) and a later use starts the command again.
awk 'BEGIN{
  cmd = "sort"
  print "b" | cmd; print "a" | cmd
  r = close(cmd); print "first", r
  print "d" | cmd; print "c" | cmd
  r = close(cmd); print "second", r
  print close(cmd), close("never opened")
}'
awk 'BEGIN{c = "cat >/dev/null; exit 3"; print "x" | c; print close(c)}'
awk 'BEGIN{r = ("exit 4" | getline x); print r, close("exit 4")}'
awk 'BEGIN{print "1" | "cat"; print "2" | "cat"; close("cat"); print "3" | "cat"}'
awk 'BEGIN{print "to file" > "out.txt"; print close("out.txt"), close("out.txt")}'
awk 'BEGIN{print fflush("none"), fflush()}'
