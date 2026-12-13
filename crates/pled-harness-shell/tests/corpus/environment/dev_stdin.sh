# Report 4.7: /dev/stdin and /dev/fd/0 name the pipe on stdin.
echo piped | cat /dev/stdin
echo viafd | cat /dev/fd/0
