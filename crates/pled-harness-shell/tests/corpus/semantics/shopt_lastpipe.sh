# Report 2.9: lastpipe keeps variables set in the last pipeline stage.
echo hi | read a; echo "[$a]"
shopt -s lastpipe
echo hi | read a; echo "[$a]"
