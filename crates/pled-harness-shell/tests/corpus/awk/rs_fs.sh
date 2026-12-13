# awk: FS single char, RS paragraph mode, default whitespace.
printf 'a b\n\nc d\ne f\n' | awk 'BEGIN{RS=""} {print NR ": " $1 "," $NF}'
printf '  lead  trail  \n' | awk '{print NF, $1}'
printf 'a;b;c' | awk 'BEGIN{RS=";"} {print NR, $0}'
