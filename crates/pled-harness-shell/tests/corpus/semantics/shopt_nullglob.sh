# Report 2.9: nullglob.
set -- *.zzz; echo "argc=$#"
shopt -s nullglob
set -- *.zzz; echo "argc=$#"
