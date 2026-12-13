# Report 5.2: a back-reference in the pattern.
printf 'abab\nabba\nxyxy\n' > f
grep -E '(ab)\1' f
grep '\(x\)\(y\)\1\2' f
