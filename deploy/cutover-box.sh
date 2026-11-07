#!/usr/bin/env bash
# The box's half of deploy/cutover.sh. Run over ssh, as root, on n3xu5-box.
#   cutover-box.sh build <stamp>        new database, objects and config in the work folder, from
#                                       the dump if one was sent, otherwise copied from beta
#   cutover-box.sh canary <stamp>       boot them in a throwaway container; live is untouched
#   cutover-box.sh links <stamp> [apply]  match forum accounts to the new user ids
#   cutover-box.sh swap <stamp>         cold backup, then put the new data in place
#   cutover-box.sh caddy <stamp>        serve n3xu5.art; beta redirects
#   cutover-box.sh undo <stamp>         put everything back
set -Eeuo pipefail
umask 077
cmd=${1:?command}; stamp=${2:?stamp}
ROOT=/opt/n3xu5d
WORK=$ROOT/cutover/$stamp
IMAGE=localhost/n3xu5d:test
APEX=n3xu5.art
BETA=beta.n3xu5.art
TEST=n3xu5d-cutover
NET=headscale-net
fail() { echo "FAIL: $*" >&2; exit 1; }
n3x() { docker run --rm --entrypoint n3x -v "$WORK:/w" "$IMAGE" "$@"; }

start_live() {
  docker run -d --name n3xu5d --restart unless-stopped --log-opt max-size=5m --log-opt max-file=2 \
    --network "$NET" -v "$ROOT/data:/data" -v "$ROOT/keys:/keys:ro" -v "$ROOT/office:/office:ro" \
    -v "$ROOT/config.toml:/app/config.toml:ro" "$IMAGE" >/dev/null
}

case $cmd in
build)
  rm -rf "$WORK/data"; mkdir -p "$WORK/data"
  docker exec n3xu5d n3x db snapshot --db /data/n3xu5.db --out "/data/.cutover-$stamp.db" >/dev/null
  mv "$ROOT/data/.cutover-$stamp.db" "$WORK/beta.db"
  if [ -s "$WORK/d1.sql" ]; then
    chown -R 10001:10001 "$WORK"
    docker run --rm --entrypoint n3x -v "$WORK:/w" "$IMAGE" import d1 --db /w/data/n3xu5.db --dump /w/d1.sql
    if [ -d "$WORK/r2" ]; then n3x import r2 --data-dir /w/data --from /w/r2; else mkdir -p "$WORK/data/objects"; chown 10001:10001 "$WORK/data/objects"; fi
  else
    cp -p "$WORK/beta.db" "$WORK/data/n3xu5.db"
    cp -a "$ROOT/data/objects" "$WORK/data/objects"
    chown -R 10001:10001 "$WORK"
  fi
  n3x import check --db /w/data/n3xu5.db --data-dir /w/data
  [ ! -e "$ROOT/data/canary.asc" ] || cp -p "$ROOT/data/canary.asc" "$WORK/data/canary.asc"
  # Clients this site needs: its own, and the forum with its secret's hash as it is.
  python3 -I - "$WORK" <<'PY'
import sqlite3, sys
work = sys.argv[1]
c = sqlite3.connect(f"{work}/data/n3xu5.db")
c.execute("ATTACH ? AS beta", (f"{work}/beta.db",))
c.execute("INSERT OR REPLACE INTO sso_clients SELECT * FROM beta.sso_clients WHERE rp_id = 'lemmy-forum'")
cols = [r[1] for r in c.execute("PRAGMA beta.table_info(sso_clients)")]
sel = ", ".join({"rp_id": "'n3xu5-apex'", "label": "'n3xu5'",
                 "redirects": "replace(redirects, 'beta.n3xu5.art', 'n3xu5.art')"}.get(n, n) for n in cols)
c.execute(f"INSERT OR REPLACE INTO sso_clients ({', '.join(cols)}) SELECT {sel} FROM beta.sso_clients WHERE rp_id = 'n3xu5-beta'")
c.commit()
print("members:", c.execute("SELECT COUNT(*) FROM users").fetchone()[0])
print("clients:", [r[0] for r in c.execute("SELECT rp_id FROM sso_clients ORDER BY rp_id")])
PY
  chown -R 10001:10001 "$WORK/data"
  python3 -I - "$ROOT/config.toml" "$WORK/config.toml" "$BETA" "$APEX" <<'PY'
import re, sys
src, dst, beta, apex = sys.argv[1:]
s = open(src).read()
s2 = s.replace(f'domain = "{beta}"', f'domain = "{apex}"').replace(f'parent = "{beta}"', f'parent = "{apex}"')
s2 = s2.replace('sso_client = "n3xu5-beta"', 'sso_client = "n3xu5-apex"')
assert s2 != s, "the config didn't change"
open(dst, "w").write(s2)
PY
  chmod 644 "$WORK/config.toml"
  echo "built $WORK"
  ;;
canary)
  docker rm -f "$TEST" >/dev/null 2>&1 || true
  trap 'docker rm -f "$TEST" >/dev/null 2>&1 || true' EXIT
  rm -rf "$WORK/canary"; cp -a "$WORK/data" "$WORK/canary"
  docker run -d --name "$TEST" --network "$NET" -v "$WORK/canary:/data" -v "$ROOT/keys:/keys:ro" \
    -v "$ROOT/office:/office:ro" -v "$WORK/config.toml:/app/config.toml:ro" "$IMAGE" >/dev/null
  ip=""
  for _ in $(seq 1 60); do
    ip=$(docker inspect -f "{{(index .NetworkSettings.Networks \"$NET\").IPAddress}}" "$TEST" 2>/dev/null || true)
    [ -n "$ip" ] && curl -s -o /dev/null -m 2 -H "Host: $APEX" "http://$ip:8080/terms" && break
    sleep 1
  done
  for check in "$APEX /terms 200" "$APEX /api/files 401" "$APEX /drive 200" "sso.n3xu5.art /join 200"; do
    read -r host path want <<<"$check"
    got=$(curl -s -o /dev/null -w '%{http_code}' -m 5 -H "Host: $host" "http://$ip:8080$path")
    echo "$host$path → $got"
    [ "$got" = "$want" ] || { docker logs "$TEST" 2>&1 | tail -20; fail "$host$path gave $got, wanted $want"; }
  done
  if docker logs "$TEST" 2>&1 | sed 's/\x1b\[[0-9;]*m//g' | grep -E " (ERROR|WARN) "; then fail "the canary logged errors"; fi
  rm -rf "$WORK/canary"
  echo "PASS: the imported data boots"
  ;;
links)
  # A forum account is tied to an n3xu5 user id, and the import changes those ids. Left alone, the
  # next member to have an old id would sign in as someone else's forum account.
  python3 -I - "$WORK" "${3:-}" <<'PY'
import json, os, sqlite3, subprocess, sys
work, apply = sys.argv[1], sys.argv[2] == "apply"
beta = sqlite3.connect(f"file:{work}/beta.db?mode=ro", uri=True)
# After the swap the new database is the live one.
db = f"{work}/data/n3xu5.db" if os.path.exists(f"{work}/data/n3xu5.db") else "/opt/n3xu5d/data/n3xu5.db"
new = sqlite3.connect(f"file:{db}?mode=ro", uri=True)
def psql(sql):
    return subprocess.run(["docker", "exec", "-i", "lemmy-db", "psql", "-U", "lemmy", "-d", "lemmy", "-At", "-v", "ON_ERROR_STOP=1"],
                          input=sql, text=True, capture_output=True, check=True).stdout
rows = [r.split("|") for r in psql("SELECT local_user_id, oauth_user_id FROM oauth_account;").split()]
keep, drop = [], []
for local, old in rows:
    who = beta.execute("SELECT handle FROM users WHERE id = ?", (int(old),)).fetchone()
    now = who and new.execute("SELECT id FROM users WHERE handle = ?", (who[0],)).fetchone()
    print(f"forum account {local}: {who[0] if who else '?'} id {old} -> {now[0] if now else 'no match: unlinked'}")
    (keep if now else drop).append((local, now[0] if now else None))
if not apply:
    sys.exit(0)
if not os.path.exists(f"{work}/links-before.json"):  # `finish` can run twice
    with open(f"{work}/links-before.json", "w") as f:
        json.dump(rows, f)
sql = ["BEGIN;"]
sql += [f"DELETE FROM oauth_account WHERE local_user_id = {int(l)};" for l, _ in drop]
sql += [f"UPDATE oauth_account SET oauth_user_id = 'moving-{int(l)}' WHERE local_user_id = {int(l)};" for l, _ in keep]
sql += [f"UPDATE oauth_account SET oauth_user_id = '{int(n)}' WHERE local_user_id = {int(l)};" for l, n in keep]
sql.append("COMMIT;")
psql("\n".join(sql))
print("forum links updated")
PY
  ;;
swap)
  [ -d "$WORK/data" ] || fail "nothing built"
  cp -p "$ROOT/config.toml" "$WORK/config.beta.toml"
  docker stop n3xu5d >/dev/null
  /usr/local/sbin/n3xu5d-backup.sh --stopped || { docker start n3xu5d >/dev/null; fail "the backup failed; beta is back up"; }
  docker rm n3xu5d >/dev/null
  mv "$ROOT/data" "$ROOT/data.beta-$stamp"
  mv "$WORK/data" "$ROOT/data"
  cp "$WORK/config.toml" "$ROOT/config.toml"
  start_live
  echo "swapped"
  ;;
caddy)
  if grep -q "^$APEX {" /opt/caddy/Caddyfile; then echo "Caddy already serves $APEX"; exit 0; fi
  cp -p /opt/caddy/Caddyfile "$WORK/Caddyfile.beta"
  python3 -I - /opt/caddy/Caddyfile "$BETA" "$APEX" <<'PY'
import re, sys
path, beta, apex = sys.argv[1:]
s = open(path).read()
block = re.compile(re.escape(beta) + r" \{\n.*?\n\}\n", re.S)
assert block.search(s), "no beta site in the Caddyfile"
s = block.sub(f"{apex} {{\n\tencode zstd gzip\n\treverse_proxy n3xu5d:8080\n}}\n\n{beta} {{\n\tredir https://{apex}{{uri}}\n}}\n", s, count=1)
open(path, "w").write(s)
PY
  docker exec caddy caddy reload --config /etc/caddy/Caddyfile --adapter caddyfile 2>&1 | tail -1 | cut -c1-80
  ;;
undo)
  [ -d "$ROOT/data.beta-$stamp" ] || fail "no beta data to go back to"
  docker stop n3xu5d >/dev/null 2>&1 || true
  docker rm n3xu5d >/dev/null 2>&1 || true
  mv "$ROOT/data" "$ROOT/data.prod-failed-$stamp"
  mv "$ROOT/data.beta-$stamp" "$ROOT/data"
  cp "$WORK/config.beta.toml" "$ROOT/config.toml"
  start_live
  if [ -f "$WORK/Caddyfile.beta" ]; then
    cat "$WORK/Caddyfile.beta" > /opt/caddy/Caddyfile
    docker exec caddy caddy reload --config /etc/caddy/Caddyfile --adapter caddyfile 2>&1 | tail -1 | cut -c1-80
  fi
  if [ -f "$WORK/links-before.json" ]; then
    python3 -I - "$WORK" <<'PY'
import json, subprocess, sys
rows = json.load(open(f"{sys.argv[1]}/links-before.json"))
sql = ["BEGIN;", "DELETE FROM oauth_account;"]
sql += [f"INSERT INTO oauth_account (local_user_id, oauth_provider_id, oauth_user_id) VALUES ({int(l)}, 1, '{int(o)}');" for l, o in rows]
sql.append("COMMIT;")
subprocess.run(["docker", "exec", "-i", "lemmy-db", "psql", "-U", "lemmy", "-d", "lemmy", "-v", "ON_ERROR_STOP=1"],
               input="\n".join(sql), text=True, capture_output=True, check=True)
print("forum links restored")
PY
  fi
  echo "beta is back"
  ;;
*) fail "unknown command $cmd" ;;
esac
