# Report 4.3: tee >(...) feeds a second consumer.
echo hello | tee >(wc -c > count.txt) > /dev/null
for i in $(seq 100); do [ -s count.txt ] && break; sleep 0.1; done
cat count.txt
