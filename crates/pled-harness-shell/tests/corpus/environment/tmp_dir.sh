# Report 1: /tmp exists and is writable (on Windows it maps to %TEMP%).
[ -d /tmp ] && echo dir
cd /tmp && echo cd-ok
f=/tmp/pled-corpus-$$.txt
echo data > "$f"
cat "$f"
cp "$f" "$f.copy" && echo copied
rm -f "$f" "$f.copy"
[ -e "$f" ] || echo removed
