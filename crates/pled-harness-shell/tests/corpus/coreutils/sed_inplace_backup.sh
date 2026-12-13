# Report 5.3: sed -i.bak keeps a backup.
printf 'one\ntwo\n' > f
sed -i.bak 's/one/1/' f
cat f f.bak
