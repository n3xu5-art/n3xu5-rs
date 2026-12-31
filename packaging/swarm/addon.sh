#!/usr/bin/env bash
# Write what an app of n3xu5 reads about the swarm add-on (docs/design/SWARM.md §16.2):
#
#   packaging/swarm/addon.sh <version> [more, for example '"file":"n3xu5-swarm-macos.dmg"']
set -euo pipefail
printf '{"interface":1,"id":"swarm","name":"swarm","version":"%s","window":"n3xu5-swarm-window","helper":"n3xu5-swarm"%s}\n' \
  "${1:?usage: addon.sh <version> [more]}" "${2:+,$2}"
