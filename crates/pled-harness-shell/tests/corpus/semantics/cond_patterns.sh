# Report 2.8: POSIX classes, globs, extglob and quoting in [[ ]].
[[ a1 == [[:alpha:]][[:digit:]] ]] && echo class
[[ a.txt == *.txt ]] && echo glob
shopt -s extglob
[[ abbc == a+(b)c ]] && echo plus
[[ axc == a@(b|x)c ]] && echo alt
[[ 'a*' == "a*" ]] && echo literal
[[ abc == "a*" ]] || echo quoted-not-glob
v=1; [[ -v v ]] && echo set; [[ -v nope ]] || echo unset
[[ -z "" && -n x && 1 -lt 2 && 3 -gt 2 ]] && echo tests
set -e; [[ -o errexit ]] && echo errexit
