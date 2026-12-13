# Report 5.5: touch creates a file and updates the mtime.
touch f; [ -f f ] && echo created
touch -d @86400 f
stat -c %Y f
touch -d @43200 f
stat -c %Y f
