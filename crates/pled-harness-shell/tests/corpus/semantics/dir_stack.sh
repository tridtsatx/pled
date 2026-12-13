# Report 2.12: pushd/popd/cd -.
mkdir d1 d2
pushd d1 >/dev/null; basename "$PWD"
pushd ../d2 >/dev/null; basename "$PWD"
popd >/dev/null; basename "$PWD"
popd >/dev/null; [ "$PWD" = "$OLDPWD" ] || echo back
cd d1; cd - >/dev/null; [ "$(basename "$PWD")" = d1 ] || echo "cd - ok"
