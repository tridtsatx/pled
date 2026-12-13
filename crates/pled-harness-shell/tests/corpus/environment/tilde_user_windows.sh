# Report 4.5: on Windows ~<current user> is the profile directory; an unknown user stays literal.
# os: windows
# A user name of digits only is `~N`, the directory stack, in bash too: not checked then.
case $USERNAME in
  *[!0-9]*)
    eval "h=~$USERNAME"
    [ "$h" = "$USERPROFILE" ] && echo same || echo "differs: $h vs $USERPROFILE"
    ;;
  *) echo same ;;
esac
echo ~nosuchuser_pled_x
