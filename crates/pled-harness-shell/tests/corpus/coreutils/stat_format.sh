# Report 5.5: stat -c with %s %Y %y.
printf 'abcde' > f
touch -d @43200 f
stat -c '%s' f
stat -c '%Y' f
stat -c '%y' f | cut -c1-4
stat -c '%n %s' f
