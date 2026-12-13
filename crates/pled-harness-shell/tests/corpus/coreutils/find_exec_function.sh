# WP4: -exec and -execdir run a builtin (basename, echo) as well as programs.
mkdir d; touch d/a d/b
find d -type f -exec basename {} \; | sort
find d -type f -execdir echo in-dir {} \; | sort
