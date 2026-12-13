# Report 5.4: .field, .[], -r, -c, sort, length.
echo '{"a":1,"b":"x"}' > f
jq .a f
jq -r .b f
jq -c . f
echo '[3,1,2]' | jq -c 'sort'
echo '[3,1,2]' | jq 'length'
echo '[1,2]' | jq '.[]'
