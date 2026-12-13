# Report 4.2: fg, bg and suspend in a non-interactive shell are errors, status 1.
fg 2>/dev/null; echo "fg rc=$?"
bg 2>/dev/null; echo "bg rc=$?"
suspend 2>/dev/null; echo "suspend rc=$?"
