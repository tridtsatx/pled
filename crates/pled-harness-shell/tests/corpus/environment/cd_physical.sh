# Report 4.8: `cd -P` prints no \\?\ prefix.
mkdir d
cd -P d
case "$PWD" in '\\?\'*) echo unc ;; *) echo plain ;; esac
