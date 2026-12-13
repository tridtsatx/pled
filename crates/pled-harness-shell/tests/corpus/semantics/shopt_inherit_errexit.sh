# Report 2.9: inherit_errexit makes $( ) inherit -e; the option must take effect, not only be accepted.
( set -e; y=$(false; echo after); echo "default [$y]" )
( set -e; shopt -s inherit_errexit; y=$(false; echo after); echo "inherit [$y]" ); echo "rc=$?"
shopt -s inherit_errexit; shopt -q inherit_errexit && echo on
