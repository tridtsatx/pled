# Report 4.5: with globstar `**` recurses.
mkdir -p d/e/f
touch a.txt d/b.txt d/e/c.txt d/e/f/d.txt
shopt -s globstar
printf '%s\n' **/*.txt | sort
