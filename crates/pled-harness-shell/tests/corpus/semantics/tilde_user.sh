# Report 4.5: ~root expands to root's home; ~ and ~/x use HOME.
# os: unix
HOME=/h
echo ~ ~/x
case ~root in '~root') echo literal ;; *) echo expanded ;; esac
