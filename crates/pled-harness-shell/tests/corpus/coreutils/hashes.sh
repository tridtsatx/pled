# md5sum and sha256sum.
printf 'hello' | md5sum
printf 'hello' | sha256sum
printf 'hello' > f; md5sum f
