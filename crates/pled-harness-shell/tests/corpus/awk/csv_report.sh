# awk: a report one-liner an agent would write.
printf 'alice,30\nbob,25\ncarol,35\n' > people.csv
awk -F, '$2 >= 30 {print $1}' people.csv
awk -F, '{s+=$2} END{printf "%.1f\n", s/NR}' people.csv
awk -F, 'BEGIN{OFS="\t"} {print $2, $1}' people.csv | sort -n
