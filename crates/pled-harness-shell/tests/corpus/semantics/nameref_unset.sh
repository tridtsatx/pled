# Report 4.6: unset -n removes the reference, not the target.
t=keep
declare -n r=t
unset -n r
echo "$t [${r-unset}]"
