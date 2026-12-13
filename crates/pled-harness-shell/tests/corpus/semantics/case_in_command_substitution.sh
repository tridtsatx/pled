# Report 4.4: `case` inside $( ... ).
x=$(case a in a) echo matched;; *) echo no;; esac)
echo "$x"
y=$(
  case "$x" in
    matched) echo yes ;;
  esac
)
echo "$y"
