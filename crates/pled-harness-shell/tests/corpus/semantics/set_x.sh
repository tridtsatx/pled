# Report 2.9: set -x traces to stderr with the + prefix.
exec 2>&1
set -x
echo traced
set +x
