# Report 1: UID/EUID are numbers and agree.
[ "$UID" = "$EUID" ] && echo same
[ "$UID" -ge 0 ] && echo numeric
