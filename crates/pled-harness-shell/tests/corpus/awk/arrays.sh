# awk: associative arrays, in, delete.
printf 'a\nb\na\nc\na\n' > f
awk '{c[$1]++} END{for (k in c) print k, c[k] | "sort"}' f
awk 'BEGIN{a["x"]=1; if ("x" in a) print "in"; delete a["x"]; if (!("x" in a)) print "gone"}'
