# awk: printf formats.
awk 'BEGIN{printf "%5.2f|%d|%s|%c|%x|%-4s|\n", 3.14159, 42.9, "str", 65, 255, "ab"}'
awk 'BEGIN{printf "%s %s\n", "a", "b"; printf "%05d\n", 42}'
