#!/usr/bin/env python3
"""Keep heavy work out of the way of a film (docs/design/MEDIA-PERF.md).

This computer may also be the one Jellyfin plays from, over the same line out. Before 2026-12-24 a
deploy sent its image to the server at full speed and an episode stopped every few seconds.

    watching.py playing        exits 0 if something is playing here, 1 if not
    watching.py wait [hours]   returns once nothing is playing; gives up after 4 hours, exit 1
    ... | watching.py pipe     passes its input on, at 4 Mbit/s while something is playing

It learns only whether something is playing, never what or for whom. Where there's no Jellyfin key, or
Jellyfin doesn't answer, nothing is playing, so on any other computer all of this does nothing.
WATCHING=ignore goes ahead at full speed. Also: WATCHING_MBIT, JELLYFIN_URL, JELLYFIN_KEY_FILE.
"""
import json
import os
import sys
import time
import urllib.request
from pathlib import Path

ENV = os.environ.get
AGAIN = float(ENV("WATCHING_EVERY", "10"))


def playing():
    if ENV("WATCHING") == "ignore":
        return False
    try:
        key = Path(ENV("JELLYFIN_KEY_FILE", Path.home() / ".config/media-pipeline/jellyfin.key")).read_text().strip()
        url = ENV("JELLYFIN_URL", "http://127.0.0.1:8096") + "/Sessions?ActiveWithinSeconds=60"
        req = urllib.request.Request(url, headers={"Authorization": f'MediaBrowser Token="{key}"'})
        with urllib.request.urlopen(req, timeout=5) as r:
            return any("NowPlayingItem" in s and s["NowPlayingItem"] and not s["PlayState"]["IsPaused"] for s in json.load(r))
    except (OSError, ValueError, KeyError, TypeError):
        return False


def say(msg):
    print(f"watching: {msg}", file=sys.stderr, flush=True)


def wait(hours):
    until, told = time.monotonic() + hours * 3600, False
    while playing():
        if time.monotonic() >= until:
            say(f"something has been playing for {hours:g} hours; WATCHING=ignore goes ahead anyway")
            return 1
        if not told:
            say("something is playing, so this waits until it's over; WATCHING=ignore goes ahead anyway")
            told = True
        time.sleep(AGAIN)
    return 0


def pipe():
    rate = float(ENV("WATCHING_MBIT", "4")) * 1e6 / 8
    look = slow = due = 0
    while chunk := sys.stdin.buffer.read1(16384):
        now = time.monotonic()
        if now >= look:
            was, slow, look = slow, playing(), now + AGAIN
            if slow and not was:
                say(f"something is playing, so this goes at {rate * 8 / 1e6:g} Mbit/s; WATCHING=ignore sends it at full speed")
        if slow:
            # Kept even over a tenth of a second, so it never leaves in bursts.
            due = max(due, now - 0.1) + len(chunk) / rate
            time.sleep(max(0, due - now))
        sys.stdout.buffer.write(chunk)
        sys.stdout.buffer.flush()
    return 0


if __name__ == "__main__":
    match sys.argv[1:]:
        case ["playing"]:
            sys.exit(0 if playing() else 1)
        case ["wait", *hours]:
            sys.exit(wait(float(hours[0]) if hours else 4))
        case ["pipe"]:
            sys.exit(pipe())
    sys.exit(__doc__)
