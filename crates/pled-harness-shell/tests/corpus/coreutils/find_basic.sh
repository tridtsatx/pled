# Report 5.1: -maxdepth -mindepth -type -name -iname -path -size -newer -empty -print -print0.
mkdir -p d/e
echo aaaa > d/a.txt; echo bb > d/e/B.TXT; : > d/e/empty.txt; : > ref; echo new > newer.txt
touch -d @1000 d/a.txt d/e/B.TXT d/e/empty.txt; touch -d @2000 ref; touch -d @3000 newer.txt
find d -maxdepth 1 | sort
find d -mindepth 2 | sort
find d -type f | sort
find d -type d | sort
find . -name '*.txt' | sort
find . -iname 'b.txt' | sort
find . -path './d/e/*' | sort
find d -type f -size -3c | sort
find d -empty | sort
find . -newer ref -type f | sort
find d -name a.txt -print
find d -name a.txt -print0 | tr '\0' '|'; echo
