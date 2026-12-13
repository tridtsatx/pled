# Report 4.5: GLOBIGNORE removes matches.
touch a.log b.txt c.log
GLOBIGNORE='*.log'
echo *
unset GLOBIGNORE
echo *
