#!/usr/bin/env bash
# The scenarios on both servers, as one gate step: start the JS reference and n3xu5d in test mode on
# free loopback ports, run `n3x smoke` against each, stop both. Exits 1 if either has a failure.
#
#   scripts/smoke-both.sh        # `just scenarios`, part of `just check`
#
# Free ports, not 8787/8080, so it can run beside `just ref-serve`/`just serve-test` or an OpenCode
# worktree's gate. Added 2026-11-12: the scenarios weren't in the gate and drifted from 3 deliberate
# changes (4d52c97). Server output lands in target/smoke-logs/.
#
# The reference is not public. Without ./reference, the scenarios run on n3xu5d only.
set -uo pipefail
cd "$(dirname "$0")/.."
reference=yes
[ -e reference/workers/auth/src/index.js ] || { reference=; echo "scenarios: no ./reference: only n3xu5d is tested"; }

free_port() { python3 -c 'import socket;s=socket.socket();s.bind(("127.0.0.1",0));print(s.getsockname()[1])'; }
ref_port=$(free_port)
rs_port=$(free_port)
logs=target/smoke-logs
mkdir -p "$logs"
cfg="$logs/n3xu5d.test.toml"
sed "s/^listen = .*/listen = \"127.0.0.1:$rs_port\"/" n3xu5d.test.toml >"$cfg"
grep -q "^listen = \"127.0.0.1:$rs_port\"" "$cfg" || { echo "scenarios: couldn't set the listen port" >&2; exit 1; }

# Build first, so a compile error is reported as one, not as a server that never answers.
cargo build -q -p n3xu5d -p n3x || exit 1

pids=()
cleanup() { for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done; wait 2>/dev/null; }
trap cleanup EXIT

if [ -n "$reference" ]; then
  node --disable-warning=ExperimentalWarning scripts/ref-server.mjs --port "$ref_port" >"$logs/reference.log" 2>&1 &
  pids+=($!)
fi
target/debug/n3xu5d --config "$cfg" >"$logs/n3xu5d.log" 2>&1 &
pids+=($!)

up() { for _ in $(seq 1 150); do curl -s -o /dev/null "http://127.0.0.1:$1/" && return 0; sleep 0.2; done; return 1; }
[ -z "$reference" ] || up "$ref_port" || { echo "scenarios: the reference didn't start; see $logs/reference.log" >&2; exit 1; }
up "$rs_port" || { echo "scenarios: n3xu5d didn't start; see $logs/n3xu5d.log" >&2; exit 1; }

rc=0
for side in ${reference:+"reference $ref_port"} "n3xu5d $rs_port"; do
  set -- $side
  out=$(target/debug/n3x smoke --base "http://127.0.0.1:$2" --server "$1" scenarios/ 2>&1)
  r=$?
  echo "$out" | grep -a -A3 "FAIL" | sed "s/^/  [$1] /"
  echo "scenarios on $1: $(echo "$out" | grep -a -E "passed, [0-9]+ failed" | tail -1)"
  [ "$r" = 0 ] || rc=1
done
exit "$rc"
