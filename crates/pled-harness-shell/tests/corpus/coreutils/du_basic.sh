# Report 5.5: du -s and -h.
mkdir d; echo x > d/f
du -s d | cut -f2
du -sh d | cut -f2
