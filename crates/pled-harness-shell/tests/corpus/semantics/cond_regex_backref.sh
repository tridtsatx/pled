# Report 2.8: a back-reference in a [[ =~ ]] regex (glibc ERE supports it).
# os: unix
[[ abab =~ (ab)\1 ]] && echo matched
echo "rc=$?"
