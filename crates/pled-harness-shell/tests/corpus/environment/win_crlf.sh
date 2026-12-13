# Report 3: Windows programs print CRLF, which the shell passes on untouched.
# os: windows
cmd /c "echo hi" | od -An -c | tr -s ' '
cmd /c "echo hi" | tr -d '\r'
