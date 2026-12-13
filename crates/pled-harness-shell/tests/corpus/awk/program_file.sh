# awk: -f program file and several input files.
echo '{print FILENAME ":" $1}' > p.awk
echo a > f1; echo b > f2
awk -f p.awk f1 f2
