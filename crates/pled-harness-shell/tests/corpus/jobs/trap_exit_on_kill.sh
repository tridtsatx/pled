# Report 4.1: a signal that ends the shell still runs the EXIT trap, status 128+n.
( trap 'echo cleanup' EXIT; kill -TERM $BASHPID ); echo "rc=$?"
