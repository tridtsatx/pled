# Report 5.5: tr -d, -s, ranges.
echo 'hello world' | tr -d 'lo'
echo 'aabbcc' | tr -s 'abc'
echo 'abc' | tr 'a-c' 'A-C'
printf 'a\r\n' | tr -d '\r' | od -An -c | tr -s ' '
