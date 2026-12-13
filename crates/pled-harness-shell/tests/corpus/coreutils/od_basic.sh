# Report 5.5 (WP1): od.
printf 'AB\n' | od -An -tx1
printf 'AB\n' | od -An -c | tr -s ' '
printf 'AB' | od -An -tu1
