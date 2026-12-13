# awk: regex and expression patterns, ranges.
printf 'apple\nbanana\ncherry\ndate\n' > f
awk '/an/' f
awk '!/an/' f
awk 'NR==2' f
awk 'NR>=2 && NR<=3' f
awk '/banana/,/date/' f
awk 'length($0) > 5' f
