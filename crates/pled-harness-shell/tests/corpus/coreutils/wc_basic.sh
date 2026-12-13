# Report 5.5: wc -l -w -c.
printf 'a b\nc\n' > f
wc -l < f
wc -w < f
wc -c < f
wc -l f
