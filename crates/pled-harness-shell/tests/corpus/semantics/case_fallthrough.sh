# Report 2.7: case with ;& and ;;&.
case a in
  a) echo first ;&
  b) echo second ;;
  c) echo third ;;
esac
case ab in
  a*) echo A ;;&
  *b) echo B ;;
  *) echo never ;;
esac
