#!/bin/sh
# For .deb, .rpm and pacman. All of the node goes with the package, for each user. An update keeps it: then the first word
# is "upgrade" for a .deb, and 1 for an .rpm. pacman does not run this at an update.
case "$1" in
  1 | upgrade | failed-upgrade | abort-*) ;;
  *)
    # The other name comes first. A node that still runs then finds no choice of its owner, and stops.
    if [ -d /var/lib/n3xu5-swarm ]; then
      rm -rf /var/lib/n3xu5-swarm.old
      mv /var/lib/n3xu5-swarm /var/lib/n3xu5-swarm.old
      rm -rf /var/lib/n3xu5-swarm.old
    fi
    ;;
esac
