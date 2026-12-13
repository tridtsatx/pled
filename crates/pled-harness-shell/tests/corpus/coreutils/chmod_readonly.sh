# chmod on NTFS, as in Git Bash: the write bits are the read-only attribute (no write bit
# left: read-only; any write bit: writable), the other bits are accepted and change nothing.
# stat and ls show the mode the attribute stands for.
# os: windows
touch f
stat -c %a f
chmod a-w f; stat -c %a f
chmod u+w f; stat -c %a f
chmod 444 f; stat -c %a f
chmod 644 f; stat -c %a f
chmod -w f; stat -c %a f
chmod +w f; stat -c %a f
chmod 600 f; chmod +x f; chmod go-rwx f; chmod 755 f; stat -c %a f
chmod 444 f; echo more >> f 2>/dev/null; echo "append rc=$?"
chmod 755 f; echo more >> f; echo "append rc=$?"
chmod -v a-w f
chmod -v a-w f
chmod -c u+w f
chmod -c 600 f
chmod -v +x f
ls -l f | cut -c1-10
chmod a-w f; ls -l f | cut -c1-10
chmod -f 644 nothing; echo "rc=$?"
mkdir -p d/e; touch d/a d/e/b
chmod -R a-w d/e; stat -c '%a %n' d/e/b
chmod -R u+w d/e; stat -c '%a %n' d/e/b
chmod a-w f; rm -f f; [ -e f ] || echo removed
