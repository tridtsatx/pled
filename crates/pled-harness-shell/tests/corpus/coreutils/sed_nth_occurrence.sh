# Report 5.3: s///N replaces the Nth match, s///Ng from the Nth on.
echo 'a a a a' | sed 's/a/X/2'
echo 'a a a a' | sed 's/a/X/2g'
