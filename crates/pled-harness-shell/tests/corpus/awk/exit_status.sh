# awk: exit codes.
awk 'BEGIN{exit 3}'; echo "rc=$?"
awk 'BEGIN{exit}'; echo "rc=$?"
