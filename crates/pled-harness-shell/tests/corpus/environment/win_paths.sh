# Report 1, 2.12: drive paths in MSYS and Windows spellings.
# os: windows
ls /c/Windows > /dev/null && echo msys
[ -d C:/Windows ] && echo mixed
[ -d "C:\\Windows" ] && echo native
cd /c/Windows && ls | head -n 1 > /dev/null && echo ls-ok
