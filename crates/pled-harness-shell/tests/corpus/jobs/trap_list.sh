# Report 4.1: trap -l lists the signals.
trap -l | grep -c SIGINT
trap -l | grep -c SIGTERM
