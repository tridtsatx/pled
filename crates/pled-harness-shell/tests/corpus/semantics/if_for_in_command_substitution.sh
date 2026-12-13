# Report 4.4: if and for inside $( ... ) work.
echo "$(if true; then echo A; fi)"
echo "$(for i in 1 2; do printf '%s' "$i"; done)"
