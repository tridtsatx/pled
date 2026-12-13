# Report 5.5: base64 and -d.
printf 'hello' | base64
printf 'aGVsbG8=' | base64 -d; echo
