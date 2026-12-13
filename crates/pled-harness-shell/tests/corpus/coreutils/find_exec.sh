# Report 5.1: -exec runs any command, with ; and +.
mkdir d; echo 1 > d/a.txt; echo 2 > d/b.txt
find d -name '*.txt' -exec echo found {} \; | sort
find d -name '*.txt' -exec cat {} + | sort
find d -type f -exec sh -c 'echo "sh:$1"' _ {} \; | sort
