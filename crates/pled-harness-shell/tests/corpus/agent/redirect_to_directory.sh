# Report 3: writing to a directory fails the plain way, status 1.
echo x > / 2>/dev/null; echo "rc=$?"
mkdir d; echo x > d 2>/dev/null; echo "rc=$?"
