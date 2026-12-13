# Report 2.12: read -r, IFS, $(<file).
printf 'a\\b c\n' > f
read -r x y < f; echo "$x|$y"
IFS=, read -r a b c <<< "1,2,3"; echo "$a$b$c"
echo "[$(<f)]"
