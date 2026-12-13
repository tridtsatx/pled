# Report 5.3: -E turns on extended syntax; BRE keeps + and | literal.
echo 'aaa' | sed -E 's/a+/X/'
echo 'a+' | sed 's/a+/X/'
echo 'a+b' | sed -E 's/a\+b/X/'
echo 'ab' | sed -E 's/(a|b)/<\1>/g'
echo 'aab' | sed -E 's/a{2}/X/'
echo 'a{2}' | sed 's/a{2}/X/'
