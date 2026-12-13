# WP4: xargs runs shell-level commands, including builtins and bash -c.
printf 'a\nb\n' | xargs -n1 bash -c 'echo "got $0"'
printf '3\n' | xargs -n1 printf '%03d\n'
printf 'f1\nf2\n' | xargs touch; ls | sort
