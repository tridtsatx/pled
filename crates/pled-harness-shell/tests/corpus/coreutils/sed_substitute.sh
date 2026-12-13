# Report 5.3: s/// with g, p, I flags.
echo 'one two one' | sed 's/one/1/'
echo 'one two one' | sed 's/one/1/g'
echo 'One' | sed 's/one/1/I'
echo 'abc' | sed -n 's/b/B/p'
echo 'a/b' | sed 's|/|:|'
