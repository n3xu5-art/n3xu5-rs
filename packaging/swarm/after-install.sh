#!/bin/sh
# For .deb, .rpm and pacman. The node of each user has its own closed folder in here. As in /tmp, a user can delete only
# their own.
mkdir -p /var/lib/n3xu5-swarm
chmod 1777 /var/lib/n3xu5-swarm
