# Report 2.3: ${#s} counts characters in a UTF-8 locale (the report's 12 is the byte count).
s="Привет"
echo "${#s}"
echo "${s:1:2}"
