# Report 5.2: -r with file names.
mkdir -p d/e; echo hit > d/a.txt; echo hit > d/e/b.txt; echo miss > d/c.txt
grep -r hit d | sort
grep -rl hit d | sort
grep -rc hit d | sort
