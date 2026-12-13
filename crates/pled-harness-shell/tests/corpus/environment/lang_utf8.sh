# WP4: LANG defaults to a UTF-8 locale where the host sets none.
# os: windows
case "$LANG" in *UTF-8*|*utf8*) echo utf8 ;; *) echo "LANG=$LANG" ;; esac
