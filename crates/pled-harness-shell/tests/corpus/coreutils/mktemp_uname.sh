# Report 5.5 (WP1): mktemp and uname.
f=$(mktemp); [ -f "$f" ] && echo made; rm -f "$f"
d=$(mktemp -d); [ -d "$d" ] && echo dir; rmdir "$d"
uname -s | grep -c .
