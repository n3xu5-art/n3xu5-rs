#!/usr/bin/env bash
# The outside watch: runs on a machine that ISN'T n3xu5-box (the Pi, once there is one: the old VPS
# meant for it was retired 2026-11-27),
# installed as /usr/local/sbin/n3xu5-outside-watch.sh, every 5 minutes by outside-watch.timer, or as a
# systemd user unit with OUTSIDE_WATCH_STATE and OUTSIDE_WATCH_ENV set (the laptop, STATE.md).
# n3xu5d-watch.sh runs on the box, so it can't report the box itself being down; this can.
#
# It only asks public URLs for an answer, so it holds no credentials but the ntfy topic
# (NTFY_URL in /etc/n3xu5-outside-watch.env, or the old /etc/gitea-backup/ntfy.env). Alerts once
# when a site has failed twice in a row (one miss is usually the network in between), and once
# when it answers again. If every site fails at once it says so in one alert: that's the box, or
# this machine's own network.
set -uo pipefail
STATE=${OUTSIDE_WATCH_STATE:-/var/lib/n3xu5-outside-watch}
SITES=${SITES:-"n3xu5.art sso.n3xu5.art git.n3xu5.art"}
mkdir -p "$STATE"
for f in ${OUTSIDE_WATCH_ENV:-} /etc/n3xu5-outside-watch.env /etc/gitea-backup/ntfy.env; do
  [ -r "$f" ] && { set -a; . "$f"; set +a; break; }
done
: "${NTFY_URL:?no ntfy topic: put NTFY_URL=… in ${OUTSIDE_WATCH_ENV:-/etc/n3xu5-outside-watch.env}}"

notify() { # <title> <priority> <message>
  curl -fsS -o /dev/null -m 20 -H "Title: $1" -H "Priority: $2" -d "$3" "$NTFY_URL" || true
}

down=() total=0
for site in $SITES; do
  total=$((total + 1))
  code=$(curl -s -o /dev/null -w '%{http_code}' -m 15 "https://$site/")
  f="$STATE/$site"; misses=0
  [ -f "$f" ] && misses=$(cat "$f")
  case $code in
    2??|3??)
      [ "$misses" -ge 2 ] && notify "n3xu5 outside: $site recovered" default "https://$site/ answers again ($code)"
      echo 0 >"$f" ;;
    *)
      misses=$((misses + 1)); echo "$misses" >"$f"
      # Exactly the second miss alerts; later ones stay quiet until it recovers.
      [ "$misses" -eq 2 ] && down+=("$site ($code)") ;;
  esac
done

if [ "${#down[@]}" -eq "$total" ] && [ "$total" -gt 1 ]; then
  notify "n3xu5 outside: EVERYTHING is unreachable" urgent "No site answered twice in a row, seen from $(hostname): ${down[*]}. The box may be down."
elif [ "${#down[@]}" -gt 0 ]; then
  notify "n3xu5 outside: ${#down[@]} site(s) FAILING" high "Seen from $(hostname): ${down[*]}"
fi
