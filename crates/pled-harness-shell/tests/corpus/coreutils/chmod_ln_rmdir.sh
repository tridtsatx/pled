# Report 5.5 (WP1): chmod, ln, rmdir. What chmod does to the mode bits is in chmod_modes (Unix)
# and chmod_readonly (Windows: NTFS has only the read-only attribute).
touch f; chmod 600 f && echo chmod-ok; chmod u+x f && echo chmod-ok
ln f hard; [ -f hard ] && echo hardlink
ln -s f soft; [ -L soft ] && echo symlink
mkdir d; rmdir d; [ -e d ] || echo removed
mkdir e; touch e/x; rmdir e 2>/dev/null; echo "rc=$?"
