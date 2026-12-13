# Report 2.9: pipefail.
false | true; echo "rc=$?"
set -o pipefail
false | true; echo "rc=$?"
true | false | true; echo "rc=$?"
echo "${PIPESTATUS[*]}"
