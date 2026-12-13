# Report 4.3: two output substitutions.
printf 'x\n' | tee >(cat > o1.txt) >(cat > o2.txt) > /dev/null
for i in $(seq 100); do [ -s o1.txt ] && [ -s o2.txt ] && break; sleep 0.1; done
cat o1.txt o2.txt
