# Report 5.5: xxd -r.
printf 'hello\n' | xxd -p | xxd -r -p
printf 'hello\n' | xxd | xxd -r
