# Report 5.3: p, d, addresses, -n, -e.
seq 1 5 > f
sed -n 2p f
sed 2d f
sed '1,2d' f
sed '/3/d' f
sed -n '$p' f
sed -n -e 1p -e 5p f
sed '2,3!d' f
