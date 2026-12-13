# rush-p WP3 (upstream #1359): a pipe carrying more than 4096 bytes does not hang.
seq 1 5000 | wc -c
seq 1 5000 | tail -n 1
yes abcdefghij | head -n 3000 | wc -l
