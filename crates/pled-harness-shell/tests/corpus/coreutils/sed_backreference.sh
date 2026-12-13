# Report 5.3: back-references in the replacement and the pattern.
echo 'hello world' | sed 's/\(hello\) \(world\)/\2 \1/'
echo 'abab' | sed -E 's/(ab)\1/X/'
echo 'name=val' | sed -E 's/(.*)=(.*)/\2=\1/'
echo 'abc' | sed 's/b/[&]/'
