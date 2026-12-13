# awk: system() runs the command through the shell, returns its exit status, and writes
# the output awk holds back before the command runs.
awk 'BEGIN{print "a"; system("echo b"); print "c"}'
awk 'BEGIN{print system("exit 0"), system("exit 7"), system("false")}'
awk 'BEGIN{print system("nonexistent_cmd_zz 2>/dev/null")}'
awk 'BEGIN{printf "no newline "; system("echo done")}'
awk 'BEGIN{system("echo out; echo err >&2")}' 2>&1
# The command sees the shell's exported variables, working directory and files.
mkdir sub && echo hello > sub/f
export Y=5
cd sub
awk 'BEGIN{system("echo y=$Y; cat f")}'
X=1 awk 'BEGIN{system("echo x=$X")}'
printf 'p\nq\n' > ../in
awk '{system("echo got " $1)}' ../in
# Pipelines, redirections and && inside the command are the shell's own.
awk 'BEGIN{system("printf \"b\\na\\n\" | sort | head -1 && echo ok")}'
awk 'BEGIN{system("echo data > made"); getline v < "made"; print v}'
awk 'BEGIN{r = system("grep -q zzz made"); print r}'
# system("") only flushes.
awk 'BEGIN{print "x"; system(""); print "y"}'
