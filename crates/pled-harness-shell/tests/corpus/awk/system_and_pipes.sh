# awk: system() and output pipes.
awk 'BEGIN{system("echo from-system")}'
awk 'BEGIN{r = system("exit 3"); print r}'
awk 'BEGIN{print "b\na" | "sort"; close("sort"); print "after"}'
