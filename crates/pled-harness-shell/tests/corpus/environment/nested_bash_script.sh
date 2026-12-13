# Report 1: `bash script.sh`.
printf 'echo "script $1"\nexit 4\n' > s.sh
bash s.sh a; echo "rc=$?"
bash ./s.sh b; echo "rc=$?"
