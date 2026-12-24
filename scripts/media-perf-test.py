#!/usr/bin/env python3
"""Tests for scripts/watching.py and deploy/media-perf.py, against a stand-in Jellyfin."""
import http.server
import importlib.util
import json
import os
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from pathlib import Path
from unittest import mock

sys.dont_write_bytecode = True
ROOT = Path(__file__).resolve().parent.parent
WATCHING = ROOT / "scripts/watching.py"


def iso(t):
    return time.strftime("%Y-%m-%dT%H:%M:%S", time.gmtime(t)) + f"{t % 1:.7f}Z"[1:]


def session(at, pos, paused=False, **more):
    """One stream as Jellyfin 12.4 describes it, with everything in it that mustn't be kept."""
    return {"Id": "s1", "UserName": "sam", "UserId": "u-sam", "RemoteEndPoint": "203.0.113.9", "Client": "Jellyfin Web",
            "DeviceName": "Firefox Android", "LastPlaybackCheckIn": iso(at),
            "PlayState": {"PositionTicks": int(pos * 1e7), "IsPaused": paused, "PlayMethod": "Transcode",
                          "AudioStreamIndex": 1, "SubtitleStreamIndex": 2},
            "TranscodingInfo": {"VideoCodec": "h264", "AudioCodec": "aac", "Height": 720, "Bitrate": 1582465,
                                "Framerate": 177.3, "HardwareAccelerationType": "nvenc",
                                "TranscodeReasons": ["AudioCodecNotSupported", "ContainerBitrateExceedsLimit"]},
            "NowPlayingItem": {"Id": "i1", "Name": "Secret Film", "SeriesName": "Secret Show", "Path": "/srv/secret.mkv",
                               "MediaStreams": [{"Index": 0, "Type": "Video", "Codec": "hevc", "BitDepth": 10, "Height": 1080,
                                                 "BitRate": 2407536, "RealFrameRate": 24.0, "DisplayTitle": "secret"},
                                                {"Index": 1, "Type": "Audio", "Codec": "ac3", "Channels": 6},
                                                {"Index": 2, "Type": "Subtitle", "Codec": "subrip"}]}, **more}


class Jellyfin(http.server.BaseHTTPRequestHandler):
    answer, status = None, 200

    def do_GET(self):
        ok = self.headers["Authorization"] == 'MediaBrowser Token="k3y"'
        body = json.dumps(Jellyfin.answer() if callable(Jellyfin.answer) else Jellyfin.answer).encode() if ok else b""
        self.send_response(self.status if ok else 401)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


class WithJellyfin(unittest.TestCase):
    def setUp(self):
        self.dir = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Jellyfin)
        self.addCleanup(self.server.server_close)
        self.addCleanup(self.server.shutdown)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        (self.dir / "key").write_text("k3y\n")
        Jellyfin.answer, Jellyfin.status = [], 200
        self.env = {**{k: v for k, v in os.environ.items() if not k.lower().endswith("_proxy") and k != "WATCHING"},
                    "JELLYFIN_URL": f"http://127.0.0.1:{self.server.server_port}", "MEDIA_PERF_DIR": str(self.dir / "perf"),
                    "JELLYFIN_KEY_FILE": str(self.dir / "key"), "WATCHING_EVERY": "0.1"}

    def run_watching(self, *args, data=None, **env):
        return subprocess.run([sys.executable, "-I", WATCHING, *args], input=data, capture_output=True, timeout=30,
                              env={**self.env, **env})


class Watching(WithJellyfin):
    def playing(self, **env):
        return self.run_watching("playing", **env).returncode == 0

    def test_only_a_running_stream_is_playing(self):
        self.assertFalse(self.playing(), "nobody signed in")
        Jellyfin.answer = [{"PlayState": {"IsPaused": False}}, {"NowPlayingItem": None, "PlayState": {"IsPaused": False}}]
        self.assertFalse(self.playing(), "signed in, playing nothing")
        Jellyfin.answer = [session(time.time(), 5, paused=True)]
        self.assertFalse(self.playing(), "paused")
        Jellyfin.answer = [session(time.time(), 5, paused=True), session(time.time(), 5)]
        self.assertTrue(self.playing())
        self.assertFalse(self.playing(WATCHING="ignore"))

    def test_no_answer_never_holds_work_up(self):
        Jellyfin.answer = [session(time.time(), 5)]
        self.assertFalse(self.playing(JELLYFIN_KEY_FILE="/nowhere"), "not the computer Jellyfin is on")
        self.assertFalse(self.playing(JELLYFIN_URL="http://127.0.0.1:9"), "Jellyfin is off")
        (self.dir / "key").write_text("old")
        self.assertFalse(self.playing(), "a key that was taken back")
        (self.dir / "key").write_text("k3y")
        for odd in ({"a": 1}, ["x"], [{"NowPlayingItem": {"Id": 1}}], None):
            Jellyfin.answer = odd
            self.assertFalse(self.playing(), odd)
        Jellyfin.status = 500
        self.assertFalse(self.playing(), "Jellyfin is broken")

    def test_wait_ends_with_the_film_and_says_so_once(self):
        end = time.monotonic() + 1
        Jellyfin.answer = lambda: [session(time.time(), 5)] if time.monotonic() < end else []
        r = self.run_watching("wait")
        self.assertEqual(r.returncode, 0)
        self.assertGreaterEqual(time.monotonic(), end)
        self.assertEqual(r.stderr.count(b"waits until it's over"), 1)
        self.assertEqual(self.run_watching("wait").stderr, b"", "nothing to say when nothing is on")

    def test_wait_gives_up_and_can_be_overruled(self):
        Jellyfin.answer = [session(time.time(), 5)]
        self.assertEqual(self.run_watching("wait", "0.0001").returncode, 1)
        self.assertEqual(self.run_watching("wait", WATCHING="ignore").returncode, 0)

    def test_pipe_slows_only_while_something_plays_and_loses_nothing(self):
        data = os.urandom(300_000)

        def sent(**env):
            start = time.monotonic()
            r = self.run_watching("pipe", data=data, WATCHING_MBIT="2", **env)
            self.assertEqual((r.returncode, r.stdout), (0, data))
            return time.monotonic() - start
        self.assertLess(sent(), 1, "nothing on: full speed")
        Jellyfin.answer = [session(time.time(), 5)]
        self.assertGreater(sent(), 1, "300 kB at 2 Mbit/s is 1.2 s")
        self.assertLess(sent(WATCHING="ignore"), 1)
        end = time.monotonic() + 0.4
        Jellyfin.answer = lambda: [session(time.time(), 5)] if time.monotonic() < end else []
        self.assertLess(sent(), 1, "back to full speed when the film ends")

    def test_nothing_about_the_film_is_said(self):
        Jellyfin.answer = [session(time.time(), 5)]
        for r in (self.run_watching("playing"), self.run_watching("wait", "0.0001"), self.run_watching("pipe", data=b"x")):
            self.assertNotRegex((r.stdout + r.stderr).decode().lower(), "secret|sam|203.0|firefox")


class Deploy(WithJellyfin):
    """deploy/redeploy.sh and scripts/gate.sh, with every command that leaves this computer replaced."""

    GOOD = "ghcr.io/n3xu5-art/n3xu5d@sha256:" + "a1" * 32

    def deploy(self, *what, checks="success", dirty="", states=GOOD, made="abc1234", **env):
        bin_ = self.dir / "bin"
        bin_.mkdir(exist_ok=True)
        (self.dir / "image").write_bytes(self.image)
        stub = f"""#!/bin/sh
echo "$(basename "$0") $(nice) $*" >>{self.dir}/log
case "$(basename "$0") $*" in
  "git status"*) printf '%s' "{dirty}" ;;
  "git rev-parse"*) echo abc1234 ;;
  "gh "*check_name=image*) printf '9\\n8\\n' ;;
  "gh "*check-runs/8/annotations*) echo "{states}" ;;
  "gh "*check-runs/9/annotations*) ;;
  "gh "*check-runs*) printf 'rust\\tcompleted\\t{checks}\\n' ;;
  "gh "*"commits/abc1234 "*) echo abc1234 ;;
  "podman save"*) cat {self.dir}/image ;;
  "ssh "*"docker load"*) gunzip >{self.dir}/arrived; echo "Loaded image" ;;
  "ssh "*"bash -s -- ghcr"*) shift; exec "$@" ;;
  "docker image inspect"*) echo "{made}" ;;
  "ssh "*"bash -s"*) cat >/dev/null; echo swapped ;;
esac
"""
        for name in ("git", "gh", "just", "podman", "docker", "ssh", "scp"):
            (bin_ / name).write_text(stub)
            (bin_ / name).chmod(0o755)
        for f in ("log", "arrived"):
            (self.dir / f).unlink(missing_ok=True)
        r = subprocess.run(what or [ROOT / "deploy/redeploy.sh"], capture_output=True, text=True, timeout=30,
                           env={**self.env, "PATH": f"{bin_}:{self.env['PATH']}", **env})
        return r, (self.dir / "log").read_text()

    image = os.urandom(200_000)

    def test_the_server_fetches_what_github_built(self):
        r, log = self.deploy()
        self.assertEqual((r.returncode, r.stdout.strip().endswith("swapped")), (0, True), r.stderr)
        did = [ln for ln in log.splitlines() if ln.startswith("docker")]
        self.assertEqual(did, [f"docker 0 pull -q {self.GOOD}", did[1], f"docker 0 tag {self.GOOD} localhost/n3xu5d:test", f"docker 0 rmi {self.GOOD}"])
        self.assertNotIn("just", log)
        self.assertNotIn("podman", log, "nothing is built or sent from here")

    def test_no_image_or_the_wrong_one_stops_before_anything_changes(self):
        odd = "ghcr.io/n3xu5-art/n3xu5d"
        for states in ("", f"{odd}:abc1234", f"{odd}@sha256:short", "ghcr.io/other/n3xu5d@sha256:" + "a1" * 32, f"{self.GOOD}; reboot"):
            r, log = self.deploy(states=states)
            self.assertEqual(r.returncode, 1, states)
            self.assertIn("gh workflow run image.yml", r.stderr)
            self.assertNotIn("ssh", log, states)
        r, log = self.deploy(made="def5678")
        self.assertEqual(r.returncode, 1)
        self.assertIn("it was made from def5678, not abc1234", r.stderr)
        for never in ("docker 0 tag", "canary", "swapped"):
            self.assertNotIn(never, log + r.stdout)

    def test_building_here_when_nothing_is_playing(self):
        r, log = self.deploy(BUILD="here")
        self.assertEqual((r.returncode, r.stdout.strip().endswith("swapped")), (0, True), r.stderr)
        self.assertEqual((self.dir / "arrived").read_bytes(), self.image)
        self.assertIn("just 19 image", log, "building gives way")

    def test_a_film_slows_the_upload_and_holds_the_swap(self):
        end = time.monotonic() + 2
        Jellyfin.answer = lambda: [session(time.time(), 5)] if time.monotonic() < end else []
        r, _ = self.deploy(BUILD="here", WATCHING_MBIT="2")
        self.assertEqual((r.returncode, r.stdout.strip().endswith("swapped")), (0, True), r.stderr)
        self.assertGreaterEqual(time.monotonic(), end)
        self.assertEqual((self.dir / "arrived").read_bytes(), self.image)
        self.assertIn("goes at 2 Mbit/s", r.stderr)
        self.assertIn("waits until it's over", r.stderr)

    def test_overruled(self):
        Jellyfin.answer = [session(time.time(), 5)]
        r, _ = self.deploy(BUILD="here", WATCHING="ignore")
        self.assertEqual((r.returncode, r.stdout.strip().endswith("swapped"), r.stderr), (0, True, ""))

    def test_the_laptops_part_of_the_gate_starts_from_a_commit_github_passed(self):
        gate = (ROOT / "scripts/gate.sh", "laptop")
        r, log = self.deploy(*gate)
        self.assertIn("ci-wait: GREEN on abc1234", r.stdout, r.stderr)
        self.assertIn("just 19 laptop", log)
        for case in ({"checks": "failure"}, {"dirty": " M x"}):
            r, log = self.deploy(*gate, **case)
            self.assertEqual(r.returncode, 1, case)
            self.assertNotIn("just", log, case)


class Perf(WithJellyfin):
    def setUp(self):
        super().setUp()
        with mock.patch.dict(os.environ, self.env, clear=True):
            spec = importlib.util.spec_from_file_location("media_perf", ROOT / "deploy/media-perf.py")
            self.p = importlib.util.module_from_spec(spec)
            spec.loader.exec_module(self.p)

    def lines(self):
        return [ln.split("\t") for f in sorted((self.dir / "perf").glob("*.tsv")) for ln in f.read_text().splitlines()[1:]]

    def row(self, **over):
        base = dict.fromkeys(self.p.FIELDS, "") | {"time": time.strftime("%Y-%m-%dT%H:%M:%S%z"), "app": "Jellyfin Web",
                                                   "method": "Transcode", "watched_s": 40, "held_s": 20, "out_mbps": 2,
                                                   "up_mbps": 2.2, "speed": 7.4, "resent_pct": 0.1, "mount_errors": 0}
        return base | over

    def test_a_stuck_stream_is_seen_though_jellyfin_moves_it_on(self):
        # Reported at 100 s; Jellyfin adds a second a second; the next report says it had been stuck for 8 of 10.
        a = self.p.mark(session(1000, 107), 1007.5)
        self.assertEqual((a[0], round(a[1])), (1000, 100))
        self.assertEqual(self.p.held(a, self.p.mark(session(1010, 102), 1010.4)), (2, 8))

    def test_pauses_jumps_and_rounding_are_not_stalls(self):
        held = self.p.held
        self.assertEqual(held((0, 0, False), (10, 9.2, False)), (9.2, 0), "a player's rounding")
        self.assertEqual(held((0, 0, False), (10, 300, False)), (0, 0), "skipped ahead")
        self.assertEqual(held((0, 300, False), (10, 20, False)), (0, 0), "skipped back")
        self.assertEqual(held((0, 0, True), (10, 1, False)), (0, 0), "was paused")
        self.assertEqual(held((0, 0, False), (10, 1, True)), (0, 0), "paused since")
        self.assertEqual(held((5, 5, False), (5, 5, False)), (0, 0), "no news")
        self.assertEqual(self.p.mark(session(1000, 100, paused=True), 1060)[1], 100, "a paused one isn't moved on")

    def test_a_line_says_how_and_never_what_or_who(self):
        start = time.time()
        Jellyfin.answer = lambda: [session(start - 20 if time.time() < start + 1 else start - 10,
                                           (100 if time.time() < start + 1 else 104) + int(time.time() - start + 10))]
        with mock.patch.dict(os.environ, self.env, clear=True):
            self.p.watch(3, 0.7)
        [line] = self.lines()
        got = dict(zip(self.p.FIELDS, line))
        self.assertEqual((got["app"], got["method"], got["hw"], got["speed"]), ("Jellyfin Web (Firefox Android)", "Transcode", "nvenc", "7.4"))
        self.assertEqual((got["source"], got["sent"]), ("hevc-10bit 1080p 2.4M ac3-6 subrip", "h264 720p 1.6M aac"))
        self.assertEqual(got["why"], "AudioCodecNotSupported,ContainerBitrateExceedsLimit")
        kept = "".join(f.name + f.read_text() for f in (self.dir / "perf").iterdir()).lower()
        for secret in ("secret", "sam", "203.0.113.9", "k3y", "s1", "i1"):
            self.assertNotIn(secret, kept)
        self.assertNotIn("\r", kept)
        self.assertEqual((self.dir / "perf").stat().st_mode & 0o777, 0o700)

    def test_a_device_named_by_its_owner_is_not_named(self):
        d = self.p.described(session(0, 0, DeviceName="Sam's Pixel", Client="Jellyfin Android"))
        self.assertEqual(d["app"], "Jellyfin Android")

    def test_a_picture_passed_on_is_as_big_as_it_was(self):
        s = session(0, 0)
        s["TranscodingInfo"] |= {"IsVideoDirect": True, "Bitrate": 12137135}
        self.assertEqual(self.p.described(s)["sent"], "copy 2.4M aac")

    def test_direct_play_with_little_said_about_it(self):
        s = session(0, 0)
        s["TranscodingInfo"], s["PlayState"], s["NowPlayingItem"] = None, {"PlayMethod": "DirectPlay"}, {"Id": "i", "Name": "x"}
        d = self.p.described(s)
        self.assertEqual((d["method"], d["why"], d["source"], d["sent"], d["speed"]), ("DirectPlay", "", "", "", ""))

    def test_two_runs_join_up(self):
        t = time.time()
        with mock.patch.dict(os.environ, self.env, clear=True):
            Jellyfin.answer = [session(t - 30, 130)]
            self.p.watch(1)
            Jellyfin.answer = [session(t, 115)]
            self.p.watch(1)
        self.assertEqual([ln[self.p.FIELDS.index("held_s")] for ln in self.lines()], ["0", "15"])

    def test_silence_is_written_and_quiet_mostly_is_not(self):
        with mock.patch.dict(os.environ, self.env, clear=True):
            for minute, want in ((61, 0), (75, 1)):
                with mock.patch.object(self.p.time, "time", lambda m=minute: 1_800_000_000 // 900 * 900 + m * 60.0):
                    self.p.watch(1)
                self.assertEqual(len(self.lines()), want, minute)
            Jellyfin.status = 500
            self.p.watch(1)
        self.assertEqual(self.lines()[0][self.p.FIELDS.index("method")], "Jellyfin didn't answer")

    SS = """State Recv-Q Send-Q Local Address:Port Peer Address:Port Process
ESTAB 0 0 127.0.0.1:41000 127.0.0.1:8096 users:(("ssh",pid=7,fd=9))
\t cubic rtt:10/5 cwnd:10 bytes_sent:700 bytes_retrans:0
ESTAB 0 0 [::1]:41002 [::1]:8096 users:(("ssh",pid=7,fd=10))
\t cubic rtt:1/5 cwnd:10 bytes_sent:900
ESTAB 0 0 10.0.0.2:5 203.0.113.9:22 users:(("ssh",pid=77,fd=3))
\t cubic rtt:999/1 cwnd:1 bytes_sent:5 bytes_retrans:5
ESTAB 0 0 10.0.0.2:6 203.0.113.9:22 users:(("ssh",pid=7,fd=3))
\t cubic rtt:129.26/1.9 mss:1448 cwnd:220 bytes_sent:1024 bytes_retrans:52 bytes_acked:900 rcv_rtt:1341.73 minrtt:122
ESTAB 0 0 127.0.0.1:8096 127.0.0.1:41000
\t cubic rtt:1/1 cwnd:10 bytes_sent:44000
ESTAB 0 0 10.0.0.2:8096 10.0.0.2:41004
\t cubic rtt:1/1 cwnd:10 bytes_sent:55000
ESTAB 0 0 [::ffff:10.0.0.2]:8096 [::ffff:10.0.0.30]:5000
\t cubic rtt:3/1 cwnd:10 bytes_sent:300
ESTAB 0 0 10.0.0.2:50000 198.51.100.4:443
\t cubic rtt:30/1 cwnd:10 bytes_sent:66000
"""
    TUNNEL, HOME = "10.0.0.2:6203.0.113.9:22", "[::ffff:10.0.0.2]:8096[::ffff:10.0.0.30]:5000"

    def test_the_way_films_leave_is_told_from_the_rest(self):
        # While a film is on, ssh's own connection to Jellyfin is the first of its list.
        self.assertEqual(self.p.films("7", self.SS), {"rtt": 129.26, "cwnd": 220, "resent": 52, "tunnel": self.TUNNEL,
                                                      "sent": {self.TUNNEL: 1024, self.HOME: 300}})
        self.assertEqual(self.p.films("0", self.SS), {"sent": {self.HOME: 300}}, "no tunnel")
        self.assertEqual(self.p.films("7", ""), {"sent": {}})

    def test_the_line_out_is_what_changed(self):
        t, home = self.TUNNEL, self.HOME
        a = {"at": 0, "cpu": 0, "idle": 0, "down": 0, "up": 0, "sent": {t: 0}, "tunnel": t, "resent": 0, "rtt": 1, "cwnd": 1}
        b = {"at": 60, "cpu": 100, "idle": 75, "down": 7_500_000, "up": 30_000_000, "sent": {t: 15_000_000, home: 3_750_000},
             "tunnel": t, "resent": 300_000, "rtt": 129.3, "cwnd": 9}
        self.assertEqual(self.p.line_out(a, b), {"cpu": 25, "out_mbps": 2.5, "up_mbps": 4.0, "down_mbps": 1.0, "rtt_ms": 129, "cwnd": 9, "resent_pct": 2.0})
        again = self.p.line_out(b, {**b, "at": 120, "up": 0, "sent": {"new": 7_500_000}, "tunnel": "new", "resent": 9, "cpu": 200})
        self.assertEqual((again["out_mbps"], again["up_mbps"], again["resent_pct"]), (1.0, "", ""), "the tunnel started again")
        self.assertEqual(self.p.line_out(a, {**b, "sent": {}})["out_mbps"], "", "nothing to count isn't nothing sent")

    def test_the_address_answers_even_when_it_says_no(self):
        with mock.patch.dict(os.environ, {"MEDIA_LINK": self.env["JELLYFIN_URL"]}):
            self.assertIsInstance(self.p.link_ms(), int, "401")
            (self.dir / "key").write_text("k3y")
            self.server.RequestHandlerClass = type("Broken", (Jellyfin,), {"do_GET": lambda s: s.send_error(502)})
            self.assertEqual(self.p.link_ms(), "down")

    def test_each_cause_is_told_apart(self):
        for over, want in (({"mount_errors": 2}, "B2 failed"), ({"speed": 0.8}, "converting was slower"), ({"up_mbps": 9}, "something else was uploading"),
                           ({"resent_pct": 3}, "losing data"), ({"link_ms": "down"}, "didn't answer"), ({}, "nothing here"),
                           # The film alone, whatever is known of it; and the receipts for a fast fetch from B2.
                           ({"up_mbps": 2.4, "out_mbps": ""}, "nothing here"), ({"up_mbps": 5.9, "down_mbps": 155.8}, "nothing here"),
                           ({"method": "DirectPlay", "speed": ""}, "nothing here"), ({"speed": ""}, "nothing here")):
            self.assertIn(want, self.p.cause({k: str(v) for k, v in self.row(**over).items()}))

    def test_the_report(self):
        with mock.patch.dict(os.environ, self.env, clear=True):
            self.assertIn("Nothing has been played", self.p.report(7))
            now = time.time()
            self.p.write([self.row(up_mbps=9, rtt_ms=130), self.row(method="DirectPlay", held_s=0, rtt_ms=130, resent_pct=2), self.row(time="2020-01-01T00:00:00+0000", held_s=600)], now)
            self.p.write([dict.fromkeys(self.p.FIELDS, "") | {"time": self.row()["time"], "method": "Jellyfin didn't answer"}], now)
            text = self.p.report(7)
        for want in ("held up 0.3 min (Transcode 50%, DirectPlay 50%)", "0.3 min  something else was uploading", "130 ms there and back, losing data in 50%", "didn't answer in 1 of"):
            self.assertIn(want, text)
        self.assertNotIn("2020", text)

    def test_a_year_is_kept(self):
        d = self.dir / "perf"
        d.mkdir()
        for m in range(1, 13):
            (d / f"perf-2024-{m:02}.tsv").write_text("x")
            (d / f"perf-2025-{m:02}.tsv").write_text("x")
        (d / "perf.tsv").write_text("the first logger's own")
        self.p.write([], time.time())
        self.assertEqual(len(list(d.glob("perf-*.tsv"))), 13)
        self.assertTrue((d / "perf.tsv").exists(), "not this program's to delete")

    def test_words_it_does_not_know(self):
        r = subprocess.run([sys.executable, "-I", ROOT / "deploy/media-perf.py", "repeat"], capture_output=True, text=True, env=self.env)
        self.assertEqual(r.returncode, 1)
        self.assertIn("report [7]", r.stderr)


if __name__ == "__main__":
    unittest.main()
