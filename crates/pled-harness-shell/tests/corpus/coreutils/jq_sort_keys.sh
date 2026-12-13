# Report 5.4: -S sorts object keys.
echo '{"b":1,"a":{"d":1,"c":2}}' | jq -S -c .
