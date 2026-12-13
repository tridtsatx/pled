# Report 4.3 and rush-p WP3: a large stream through a substitution does not hang.
wc -l < <(seq 1 20000)
wc -c < <(seq 1 20000)
