# Report 5.5: touch -t, -d, -r.
TZ=UTC touch -t 200001020304 f
TZ=UTC stat -c %Y f
touch -d '@946684800' g
touch -r g h
stat -c %Y h
