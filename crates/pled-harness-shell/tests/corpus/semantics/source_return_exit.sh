# Report 2.12: source with return N and exit N.
echo 'return 7' > r.sh; echo 'exit 5' > e.sh
source ./r.sh; echo "rc=$?"
( source ./e.sh; echo not-reached ); echo "rc=$?"
