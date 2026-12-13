# Report 3: a builtin's errors are worded as bash words them: `bash: NAME: ...`, an invalid
# option with the usage line after it (status 2), a missing file or directory named as the
# script wrote it.
cd -Q 2>&1 | head -1
cd -Q 2>/dev/null; echo "rc=$?"
read -Z x 2>&1 | head -1
type nope_zz 2>&1
local x=1 2>&1
pushd /nonexistent_zz 2>&1; echo "rc=$?"
{ echo x > nonexistent_zz/f; } 2>&1; echo "rc=$?"
{ cat < nonexistent_zz; } 2>&1; echo "rc=$?"
export 1a=b 2>&1; echo "rc=$?"
