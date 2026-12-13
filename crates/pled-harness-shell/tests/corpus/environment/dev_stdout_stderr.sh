# Report 4.7: /dev/stdout and /dev/stderr as redirect targets.
echo to-stdout >> /dev/stdout
{ echo to-stderr >> /dev/stderr; } 2>&1
