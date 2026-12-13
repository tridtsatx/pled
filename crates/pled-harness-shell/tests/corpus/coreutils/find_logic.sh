# Report 5.1: !, -o, -a, parentheses.
mkdir d; touch d/a.txt d/b.log d/c.md
find d -type f ! -name '*.log' | sort
find d -type f \( -name '*.txt' -o -name '*.md' \) | sort
find d -type f -name 'a*' -a -name '*.txt'
