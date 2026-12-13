# Report 2.6: writing a readonly variable fails.
readonly R=1
( R=2 ) 2>/dev/null
echo "rc=$? R=$R"
