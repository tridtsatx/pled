# Report 2.6: `local` outside a function fails with status 1.
local x=1 2>/dev/null
echo "rc=$?"
