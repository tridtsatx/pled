# Report 2.6: eval and source define functions with arrays and quotes.
eval 'f() { local a=("x y" z); echo "${a[0]}|${a[1]}"; }'
f
printf '%s\n' 'g() { echo "from source: $1"; }' > lib.sh
source ./lib.sh
g arg
. ./lib.sh
g again
