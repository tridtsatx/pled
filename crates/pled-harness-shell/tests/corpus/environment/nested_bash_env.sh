# Nested shells see exports and the working directory, and read stdin.
export V=exported
mkdir sub
bash -c 'echo "$V"'
( cd sub && bash -c 'basename "$PWD"' )
echo piped | bash -c 'cat'
bash -c 'W=inner'; echo "[${W-unset}]"
