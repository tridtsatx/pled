# Report 1: `bash -c` and `sh -c` run (there is no bash.exe on Windows).
bash -c 'echo nested'
bash -c 'echo "$0 $1"' name arg
sh -c 'echo from-sh'
bash -c 'exit 3'; echo "rc=$?"
