# Report 2.3: parameter expansion operators.
unset u; echo "${u:-D}"; echo "${u:=A}"; echo "$u"; echo "${u:+X}"
p=/a/b/c.tar.gz
echo "${p##*/}" "${p%/*}" "${p##*.}"
v=foo; echo "${v/oo/00}" "${v//o/0}"
name=ref; ref=target; echo "${!name}"
arr=(a b c); echo "${!arr[@]}" "${arr[@]:1:1}" "${#arr[@]}"
s=hello; echo "${s^^} ${s,,} ${s^}"
w='it is'; echo "${w@Q} ${w@U} ${w@L}"
echo "${#s}"
