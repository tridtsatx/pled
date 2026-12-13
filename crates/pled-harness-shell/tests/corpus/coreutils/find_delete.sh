# Report 5.1: -delete.
mkdir -p d/e; touch d/a.tmp d/e/b.tmp d/keep
find d -name '*.tmp' -delete
find d | sort
