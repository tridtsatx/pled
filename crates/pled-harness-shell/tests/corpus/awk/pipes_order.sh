# awk: output pipes. Output awk holds back is written before a new pipe starts and at
# close(); at exit the commands end before the rest is written (GNU awk's order).
printf 'b\na\nc\n' > f
awk '{print $1 | "sort"} END{print "total", NR}' f
awk 'BEGIN{print "b" | "cat"; print "a"}'
awk 'BEGIN{print "a"; print "b" | "cat"; print "c"; close("cat"); print "d"}'
awk 'BEGIN{print "a"; print "b" | "cat"; print "c"; fflush(); print "d"}'
awk 'BEGIN{printf "%s-%s\n", "x", "y" | "cat"; printf("%d\n", 7) | "cat"}'
awk 'BEGIN{print "z\ny" | "sort | sed s/^/-/"; close("sort | sed s/^/-/"); print "after"}'
awk 'BEGIN{print "a" | "sort"; print "b" | "sort -r"}'
awk '{print > "/dev/stdout"; print $1 | "cat"}' f
awk 'BEGIN{print "x" | "cat 1>&2"; print "y"}' 2>&1
