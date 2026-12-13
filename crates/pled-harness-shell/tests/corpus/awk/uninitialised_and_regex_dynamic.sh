# awk: dynamic regex strings and special characters.
echo 'a.b' | awk '{n=split($0, p, "."); print n, p[2]}'
echo 'foo123' | awk '{gsub(/[0-9]+/, "<&>"); print}'
echo 'a b' | awk '$1 ~ "^a" {print "match"}'
