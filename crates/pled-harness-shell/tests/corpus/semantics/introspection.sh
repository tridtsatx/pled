# Report 2.12: command -v, type, builtin, printf -v, compgen.
command -v echo
command -v nosuchcmd_zz || echo "rc=$?"
type -t cd; type -t ls_zz || echo none
f() { :; }; type -t f
builtin echo via-builtin
printf -v out '%03d' 7; echo "$out"
myvar=1; compgen -A variable | grep -x myvar
compgen -A function | grep -x f
compgen -A builtin | grep -x cd
