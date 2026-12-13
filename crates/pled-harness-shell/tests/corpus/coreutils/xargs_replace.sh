# Report 5.5: xargs -I.
printf 'a\nb\n' | xargs -I{} echo "[{}]"
printf 'a\nb\n' | xargs -I% sh -c 'echo "<%>"'
