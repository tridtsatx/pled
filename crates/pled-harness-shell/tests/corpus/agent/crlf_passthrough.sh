# Report 3: CR bytes pass through pipes, read and variables untouched.
printf 'a\r\n' | od -An -c | tr -s ' '
printf 'a\r\n' | { read -r x; printf '%s' "$x" | od -An -c | tr -s ' '; }
printf 'a\r\nb\r\n' | tr -d '\r'
