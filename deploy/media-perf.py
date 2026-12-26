#!/usr/bin/env python3
"""How Jellyfin's streams are going, and what held them up (docs/design/MEDIA-PERF.md).

    media-perf.py              watch for 50 seconds, then write one line per stream (run every minute)
    media-perf.py report [7]   the last days in plain words

Lines go to ~/.local/state/media-perf/perf-YYYY-MM.tsv; a year of them is kept. They say how
something was sent, never what it was or who watched: no title, account, device name or address.
Settings, all optional: JELLYFIN_URL, JELLYFIN_KEY_FILE, MEDIA_PERF_DIR, TUNNEL_UNIT, MOUNT_UNIT, MEDIA_LINK.
"""
import csv
import datetime
import hashlib
import json
import os
import re
import subprocess
import sys
import time
import urllib.error
import urllib.request
from collections import Counter, defaultdict
from pathlib import Path

ENV = os.environ.get
JELLYFIN = ENV("JELLYFIN_URL", "http://127.0.0.1:8096")
KEY = Path(ENV("JELLYFIN_KEY_FILE", Path.home() / ".config/media-pipeline/jellyfin.key"))
DIR = Path(ENV("MEDIA_PERF_DIR", Path.home() / ".local/state/media-perf"))
LOOKS, EVERY = 5, 10
FIELDS = """time stream app method why source sent hw speed watched_s held_s
    load cpu gpu enc dec out_mbps up_mbps down_mbps rtt_ms cwnd resent_pct mount_errors link_ms""".split()
# A web player's "device" is its browser, which decides what it can play. Any other device's name
# is whatever its owner called it, so it isn't kept.
BROWSER = re.compile(r"(Chrome|Edge Chromium|Edge|Firefox|Opera|Safari|Web Browser|Samsung Smart TV|LG Smart TV|"
                     r"Titan OS|Vega OS|Opera TV|Xbox One|Sony PS4)( iPad| iPhone| Android)?")


def sh(*cmd):
    try:
        return subprocess.run(cmd, capture_output=True, text=True, timeout=20).stdout
    except (OSError, subprocess.TimeoutExpired):
        return ""


def seconds(iso):
    """Jellyfin's times carry seven decimals; Python before 3.11 reads six at most."""
    m = re.match(r"(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d)(\.\d+)?", iso)
    whole = datetime.datetime.fromisoformat(m[1]).replace(tzinfo=datetime.timezone.utc).timestamp()
    return whole + float(m[2] or 0)


def playing():
    """Jellyfin's sessions with something playing; None when it doesn't answer."""
    try:
        auth = {"Authorization": f'MediaBrowser Token="{KEY.read_text().strip()}"'}
        req = urllib.request.Request(f"{JELLYFIN}/Sessions?ActiveWithinSeconds=90", headers=auth)
        with urllib.request.urlopen(req, timeout=8) as r:
            return [s for s in json.load(r) if s.get("NowPlayingItem")]
    except (OSError, ValueError):
        return None


def mark(s, now):
    """When the player last reported, where it was then, and whether it was paused.

    Between reports Jellyfin moves the position on by itself, a second a second, so that is taken
    off again: a stream that is stuck would look fine otherwise."""
    p = s.get("PlayState") or {}
    at, pos, paused = seconds(s["LastPlaybackCheckIn"]), (p.get("PositionTicks") or 0) / 1e7, bool(p.get("IsPaused"))
    return at, pos if paused else pos - max(0, int(now - at)), paused


def held(a, b):
    """(seconds watched, seconds held up) between two reports. A pause or a jump says nothing."""
    took, moved = b[0] - a[0], b[1] - a[1]
    if took <= 0 or a[2] or b[2] or moved < -2 or moved > took + 3:
        return 0, 0
    late = took - moved
    return min(moved, took), late if late > 2 else 0


def kind(stream, rate):
    v = stream.get("Codec") or "?"
    if stream.get("Type") != "Video":
        return f"{v}-{stream.get('Channels') or '?'}"
    ten = "-10bit" if stream.get("BitDepth") == 10 else ""
    return f"{v}{ten} {stream.get('Height') or '?'}p {rate / 1e6:.1f}M"


def described(s):
    item, play, t = s["NowPlayingItem"], s.get("PlayState") or {}, s.get("TranscodingInfo") or {}
    streams = item.get("MediaStreams") or []
    video = next((x for x in streams if x.get("Type") == "Video"), {})
    chosen = {x.get("Index"): x for x in streams}
    audio = chosen.get(play.get("AudioStreamIndex")) or next((x for x in streams if x.get("Type") == "Audio"), {})
    sub = chosen.get(play.get("SubtitleStreamIndex"), {}) if (play.get("SubtitleStreamIndex") or -1) >= 0 else {}
    source = " ".join(filter(None, [
        kind(video, video.get("BitRate") or 0) if video else "", kind(audio, 0) if audio else "", sub.get("Codec", "")]))
    sent = speed = ""
    if t:
        # For a picture passed on as it is, Jellyfin gives the most it was allowed, not what it is.
        how, rate = (("copy", video.get("BitRate")) if t.get("IsVideoDirect") else
                     (f"{t.get('VideoCodec') or '-'} {t.get('Height') or '?'}p", t.get("Bitrate")))
        sent = f"{how} {(rate or 0) / 1e6:.1f}M {'copy' if t.get('IsAudioDirect') else t.get('AudioCodec') or '-'}"
        fps = video.get("RealFrameRate") or video.get("AverageFrameRate")
        if t.get("Framerate") and fps and not t.get("IsVideoDirect"):
            speed = round(t["Framerate"] / fps, 1)
    client = s.get("Client") or "?"
    if BROWSER.fullmatch(s.get("DeviceName") or ""):
        client += f" ({s['DeviceName']})"
    return {"app": client, "method": play.get("PlayMethod") or "?", "why": ",".join(t.get("TranscodeReasons") or []),
            "source": source, "sent": sent, "hw": t.get("HardwareAccelerationType") or "", "speed": speed}


def host(address):
    """The address out of `ss`'s address and port."""
    return address.rpartition(":")[0].strip("[]").removeprefix("::ffff:")


def films(pid, txt, port="8096"):
    """What the kernel says of the connections films leave by, out of `ss -tipn`: the tunnel's to the
    server, and Jellyfin's own to viewers at home.

    ssh also holds a connection to Jellyfin for everyone watching. It never leaves the computer, and
    it came first in the list, so until 2026-12-24 it was read for the tunnel while a film was on."""
    t, sent = {}, {}
    for block in re.split(r"\n(?=\S)", txt):
        head = block.split("\n")[0].split()
        if len(head) < 5 or head[0] != "ESTAB":
            continue
        ours, theirs = host(head[3]), host(head[4])
        if theirs in ("::1", ours) or theirs.startswith("127."):
            continue

        def of(name):
            m = re.search(rf"(?<![\w]){name}:([\d.]+)", block)
            return float(m[1]) if m else 0.0
        tunnel = f"pid={pid}," in block
        if tunnel:
            t = {"rtt": of("rtt"), "cwnd": int(of("cwnd")), "resent": of("bytes_retrans"), "tunnel": head[3] + head[4]}
        if tunnel or head[3].endswith(f":{port}"):
            sent[head[3] + head[4]] = of("bytes_sent") or of("bytes_acked")
    return {**t, "sent": sent}


def counters():
    """Running totals, to be taken from one another a minute apart."""
    cpu = [int(x) for x in Path("/proc/stat").read_text().split("\n", 1)[0].split()[1:]]
    # The interface the internet is on; a VPN's own would count the same bytes twice.
    route = [r.split() for r in Path("/proc/net/route").read_text().splitlines()[1:]]
    iface = next((r[0] for r in route if r[1] == "00000000"), "")
    net = [0, 0]
    for line in Path("/proc/net/dev").read_text().splitlines():
        name, _, rest = line.partition(":")
        if iface and name.strip() == iface:
            net = [int(rest.split()[0]), int(rest.split()[8])]
    pid = sh("systemctl", "--user", "show", ENV("TUNNEL_UNIT", "media-tunnel.service"), "-p", "MainPID", "--value").strip()
    t = films(pid or "0", sh("ss", "-tipn"), JELLYFIN.rpartition(":")[2].strip("/"))
    return {"at": time.time(), "cpu": sum(cpu), "idle": cpu[3] + cpu[4], "down": net[0], "up": net[1], **t}


def line_out(a, b):
    """The laptop and its line between two readings of `counters`."""
    took = max(1e-3, b["at"] - a["at"])

    def mbps(more):
        return round(more * 8e-6 / took, 1) if more >= 0 else ""
    # A connection that wasn't there before has sent all it has since.
    went = {k: n - a["sent"].get(k, 0) for k, n in b["sent"].items()}
    same = b.get("tunnel") == a.get("tunnel")
    sent, again = went.get(b.get("tunnel"), 0), b.get("resent", 0) - a.get("resent", 0)
    return {"cpu": round(100 * (1 - (b["idle"] - a["idle"]) / max(1, b["cpu"] - a["cpu"]))),
            "out_mbps": mbps(sum(went.values())) if went else "",
            "up_mbps": mbps(b["up"] - a["up"]), "down_mbps": mbps(b["down"] - a["down"]),
            "rtt_ms": round(b["rtt"]) if "rtt" in b else "", "cwnd": b.get("cwnd", ""),
            "resent_pct": round(100 * again / sent, 1) if same and sent > 0 else ""}


def link_ms():
    """How long the address people use takes to answer, there and back."""
    url = ENV("MEDIA_LINK")
    if not url:
        return ""
    start = time.monotonic()
    try:
        with urllib.request.urlopen(f"{url.rstrip('/')}/System/Ping", timeout=10):
            return round(1000 * (time.monotonic() - start))
    except urllib.error.HTTPError as e:
        # It answered, if only to say no.
        return "down" if e.code >= 500 else round(1000 * (time.monotonic() - start))
    except (OSError, ValueError):
        return "down"


def write(rows, now):
    DIR.mkdir(mode=0o700, parents=True, exist_ok=True)
    out = DIR / f"perf-{time.strftime('%Y-%m', time.localtime(now))}.tsv"
    new = not out.exists()
    with out.open("a", newline="") as f:
        w = csv.DictWriter(f, FIELDS, delimiter="\t", restval="", lineterminator="\n")
        if new:
            w.writeheader()
        w.writerows(rows)
    for old in sorted(DIR.glob("perf-????-??.tsv"))[:-13]:
        old.unlink()


def watch(looks=LOOKS, every=EVERY):
    # Where each stream was when the last run ended, so nothing between two runs is missed. The
    # names in here are hashes, and it is written over every minute.
    state = DIR / "last.json"
    try:
        last = json.loads(state.read_text())
    except (OSError, ValueError):
        last = {}
    was, before, seen, answered = last, counters(), {}, False
    for look in range(looks):
        if look:
            time.sleep(every)
        sessions = playing()
        answered |= sessions is not None
        for s in sessions or []:
            name, now = hashlib.sha256(f"{s['Id']}{s['NowPlayingItem'].get('Id')}".encode()).hexdigest()[:16], time.time()
            m = mark(s, now)
            row = seen.setdefault(name, {"watched_s": 0, "held_s": 0})
            if name in was and m[0] - was[name][0] < 300:
                good, bad = held(was[name], m)
                row["watched_s"] += good
                row["held_s"] += bad
            d = described(s)
            d["speed"] = d["speed"] or row.get("speed", "")
            row.update(d)
            was = {**was, name: m}
    now = time.time()
    if not seen and answered and int(now / 60) % 15:
        rows = []  # nothing on: a line every quarter of an hour shows how the link is by itself
    else:
        errors = sh("journalctl", "--user", "-u", ENV("MOUNT_UNIT", "media-b2-mount.service"), "--since", "-1 min",
                    "--no-pager", "-q")
        gpu = sh("nvidia-smi", "--query-gpu=utilization.gpu,utilization.encoder,utilization.decoder",
                 "--format=csv,noheader,nounits").replace(" ", "").strip().split(",")
        common = {"time": time.strftime("%Y-%m-%dT%H:%M:%S%z", time.localtime(now)),
                  **line_out(before, counters()), "load": round(os.getloadavg()[0], 1), "link_ms": link_ms(),
                  "mount_errors": len(re.findall(r"(?im)^.*\b(?:error|retry|timeout)", errors)),
                  **dict(zip(("gpu", "enc", "dec"), gpu if len(gpu) == 3 else ()))}
        rows = [{**common, **r, "stream": n, "watched_s": round(r["watched_s"]), "held_s": round(r["held_s"])}
                for n, r in enumerate(seen.values(), 1)]
        rows = rows or [{**common, "method": "" if answered else "Jellyfin didn't answer"}]
    write(rows, now)
    state.write_text(json.dumps({k: was[k] for k in seen}))


def num(row, k):
    try:
        return float(row.get(k) or 0)
    except ValueError:
        return 0.0


def cause(r):
    """The likeliest reason a stream was held up in this minute, the most telling sign first."""
    if num(r, "mount_errors"):
        return "reading the files from B2 failed"
    if "Transcode" in r["method"] and 0 < num(r, "speed") < 1.1:
        return "converting was slower than playing"
    # Fetching sends a little back too: about 3% of what comes in, as receipts.
    others = num(r, "up_mbps") - num(r, "out_mbps") - 0.03 * num(r, "down_mbps")
    if r["out_mbps"] != "" and others > max(1, num(r, "out_mbps") / 2):
        return "something else was uploading from this computer"
    if num(r, "resent_pct") >= 1:
        return "the line to the server was losing data"
    if r.get("link_ms") == "down":
        return "the address didn't answer"
    return "nothing here: their own connection, a short pause, or a skip back"


def report(days):
    rows, since = [], time.strftime("%Y-%m-%d", time.localtime(time.time() - (days - 1) * 86400))
    for f in sorted(DIR.glob("perf-????-??.tsv")):
        with f.open(newline="") as h:
            rows += [r for r in csv.DictReader(h, delimiter="\t") if r["time"][:10] >= since]
    on = [r for r in rows if r["app"]]
    if not on:
        return f"Nothing has been played since {since}."
    by, out = defaultdict(list), []
    for r in on:
        by[r["time"][:10]].append(r)
    for day, rs in sorted(by.items()):
        watched, late = sum(num(r, "watched_s") for r in rs), sum(num(r, "held_s") for r in rs)
        ways = Counter(r["method"] for r in rs)
        out.append(f"{day}  {watched / 3600:4.1f} h watched, held up {late / 60:.1f} min"
                   f" ({', '.join(f'{m} {100 * n // len(rs)}%' for m, n in ways.most_common())})")

    def table(title, count, unit):
        if count:
            out.extend(["", title, *(f"  {n:g} {unit}  {what}" for what, n in count.most_common(6))])
    late, why, slow = Counter(), Counter(), Counter()
    for r in on:
        if num(r, "held_s") >= 3:
            late[cause(r)] += round(num(r, "held_s") / 60, 1)
            slow[f"{r['source']} -> {r['sent'] or 'as it is'}, {r['app']}"] += 1
        for w in filter(None, r["why"].split(",")):
            why[f"{w} ({r['app']})"] += 1
    table("What held it up:", late, "min")
    table("Where:", slow, "min of it")
    table("Why it was converted:", why, "min")
    quiet = [r for r in rows if num(r, "rtt_ms")]
    if quiet:
        mid = sorted(num(r, "rtt_ms") for r in quiet)[len(quiet) // 2]
        lost = sum(num(r, "resent_pct") >= 1 for r in quiet)
        out += ["", f"The line: {mid:.0f} ms there and back, losing data in {100 * lost // len(quiet)}% of the minutes looked at."]
    down = sum(r["method"] == "Jellyfin didn't answer" for r in rows)
    if down:
        out.append(f"Jellyfin didn't answer in {down} of the minutes looked at.")
    return "\n".join(out)


if __name__ == "__main__":
    if sys.argv[1:2] == ["report"]:
        print(report(int(sys.argv[2]) if len(sys.argv) > 2 else 7))
    elif len(sys.argv) == 1:
        watch()
    else:
        sys.exit(__doc__)
