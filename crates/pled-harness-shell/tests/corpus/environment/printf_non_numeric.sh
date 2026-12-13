# Report 4.8: `printf %d x` fails with status 1, prints 0, and the error carries no program name.
printf '%d\n' x 2>/dev/null; echo "rc=$?"
printf '%d\n' x 2>&1 >/dev/null | sed 's/^bash: line [0-9]*: /bash: /' | cut -c1-13
