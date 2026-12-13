# Report 4.3: diff <(...) <(...).
diff <(echo a) <(echo b); echo "rc=$?"
diff <(echo same) <(echo same); echo "rc=$?"
