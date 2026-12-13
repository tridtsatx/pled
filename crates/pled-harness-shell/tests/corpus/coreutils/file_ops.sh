# cp, mv, rm, mkdir -p, ls, basename, dirname, realpath, tac, rev, nl, paste.
mkdir -p a/b/c; echo x > a/f
cp a/f a/g; mv a/g a/h; ls a | sort
rm a/h; rm -r a/b; ls a
basename /x/y/z.txt .txt; dirname /x/y/z.txt
printf 'l1\nl2\nl3\n' | tac
echo abc | rev
printf 'a\nb\n' | nl
printf 'a\nb\n' > p1; printf 'c\nd\n' > p2; paste p1 p2
