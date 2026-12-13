# Report 2.6: getopts in a loop.
set -- -a -b val rest
while getopts "ab:" opt; do
  case $opt in
    a) echo "opt=a" ;;
    b) echo "opt=b arg=$OPTARG" ;;
  esac
done
shift $((OPTIND-1)); echo "rest=$*"
