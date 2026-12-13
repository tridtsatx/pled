# Report 5.5: cut -f -c -d.
printf 'a:b:c\n' | cut -d: -f2
printf 'a:b:c\n' | cut -d: -f1,3
printf 'abcdef\n' | cut -c2-4
