# diff -u and plain diff on files.
printf 'a\nb\n' > x; printf 'a\nc\n' > y
diff x y; echo "rc=$?"
diff -u x y | tail -n +3; echo "rc=$?"
diff x x; echo "rc=$?"
