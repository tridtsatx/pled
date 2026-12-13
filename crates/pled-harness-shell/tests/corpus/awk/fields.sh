# awk: fields, NR, NF, -F.
printf 'a b c\nd e f\n' > f
awk '{print $2}' f
awk '{print NR, NF}' f
awk '{print $NF}' f
awk -F: '{print $1}' <<< 'x:y'
awk -F'[:,]' '{print $2}' <<< 'a:b,c'
