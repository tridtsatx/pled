# Report 2.1: single, double, ANSI-C quoting, printf %q.
x=val
echo 'single $x' "double $x"
echo $'a\tb' $'\x41é'
echo "tab:\ta"
printf '%q\n' 'a b' "a'b" $'a\nb' 'a$b'
