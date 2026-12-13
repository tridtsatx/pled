# awk: ENVIRON and ARGV.
X=val awk 'BEGIN{print ENVIRON["X"]}'
awk 'BEGIN{print ARGC, ARGV[1], ARGV[2]}' one two
