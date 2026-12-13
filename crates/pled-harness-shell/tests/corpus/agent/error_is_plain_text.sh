# Errors reach the model as plain text: no ANSI escapes, `bash: ` prefix.
{ nosuch_cmd_zz; cat /no/such/file; } 2>&1 | grep -c "$(printf '\033')" || true
nosuch_cmd_zz 2>&1 | cut -c1-6
