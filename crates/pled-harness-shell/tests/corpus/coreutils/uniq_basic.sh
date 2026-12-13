# Report 5.5: uniq -c, -d.
printf 'a\na\nb\nc\nc\nc\n' | uniq
printf 'a\na\nb\nc\nc\nc\n' | uniq -c
printf 'a\na\nb\nc\nc\nc\n' | uniq -d
