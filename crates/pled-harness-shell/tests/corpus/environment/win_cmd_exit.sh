# Report 5.6: cmd.exe and powershell run and pass their exit codes.
# os: windows
cmd /c "exit 3"; echo "rc=$?"
powershell -NoProfile -Command "exit 5"; echo "rc=$?"
