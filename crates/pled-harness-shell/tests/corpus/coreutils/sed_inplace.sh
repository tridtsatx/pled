# Report 5.3: sed -i edits the file.
printf 'one\ntwo\n' > f
sed -i 's/one/1/' f
cat f
