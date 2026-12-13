# Report 5.5 (WP1): comm.
printf 'a\nb\nc\n' > l; printf 'b\nc\nd\n' > r
comm l r
comm -12 l r
comm -23 l r
