# awk: -v, OFS, ORS, $1=$1, uninitialised values.
echo 'a b c' | awk -v sep=- 'BEGIN{OFS=sep} {$1=$1; print}'
echo 'a b' | awk 'BEGIN{ORS="|"} {print $1; print $2} END{printf "\n"}'
awk 'BEGIN{print x+0, "[" x "]"}'
echo 'a b c' | awk '{$2=""; print}'
