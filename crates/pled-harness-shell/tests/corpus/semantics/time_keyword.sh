# Report 2.12: time and time -p print real/user/sys.
{ time -p true; } 2>&1 | cut -d' ' -f1
