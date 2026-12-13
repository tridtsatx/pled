# Report 5.5: tee and tee -a.
echo one | tee f
echo two | tee -a f > /dev/null
cat f
