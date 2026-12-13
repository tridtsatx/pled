# Report 5.1: -mtime, -mmin, -atime, -amin.
mkdir d; touch d/new; touch -d @1000 d/old
find d -type f -mtime +1 | sort
find d -type f -mtime -1 | sort
find d -type f -mmin -60 | sort
find d -type f -amin +60 | sort
