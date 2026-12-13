# Report 4.6: declare -n makes r an alias of vv.
vv=old
declare -n r=vv
r=new
echo "$vv $r"
