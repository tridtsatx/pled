# awk: print > file.
awk 'BEGIN{print "x" > "out.txt"; print "y" >> "out.txt"; close("out.txt"); while ((getline l < "out.txt") > 0) print l}'
awk 'BEGIN{print "to-stderr" > "/dev/stderr"}' 2>&1
