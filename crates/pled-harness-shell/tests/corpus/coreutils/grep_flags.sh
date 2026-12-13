# Report 5.2: -n -c -v -i -w -x -F -o -m -q -l -E.
printf 'apple\nBanana\ncherry\napple pie\n' > f
grep -n apple f
grep -c apple f
grep -v apple f
grep -i banana f
grep -w apple f
grep -x apple f
grep -F 'a.p' f; echo "rc=$?"
grep -o 'p*le' f
grep -m 1 apple f
grep -q cherry f; echo "rc=$?"
grep -l apple f
grep -E 'ch(e|a)rry' f
