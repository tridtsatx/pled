# Report 2.9: set -f disables globbing.
touch a.txt b.txt
echo *.txt
set -f; echo *.txt
set +f; echo *.txt
