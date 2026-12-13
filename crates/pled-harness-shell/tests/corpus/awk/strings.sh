# awk: sub, gsub, match, substr, length, split, toupper, tolower, index.
awk 'BEGIN{s="hello world"; sub(/o/,"0",s); print s; gsub(/o/,"0",s); print s}'
awk 'BEGIN{print match("foobar", /o+/), RSTART, RLENGTH}'
awk 'BEGIN{print substr("hello", 2, 3), length("hello"), toupper("a"), tolower("B"), index("hello","l")}'
awk 'BEGIN{n=split("a:b:c", p, ":"); print n, p[1], p[3]}'
awk 'BEGIN{x = "A" "B"; print x}'
