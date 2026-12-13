# awk: string vs numeric comparison.
echo '10 9' | awk '{print ($1 > $2)}'
echo 'a b' | awk '{print ($1 < $2)}'
awk 'BEGIN{print ("10" < "9"), (10 < 9)}'
