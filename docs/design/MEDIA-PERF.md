# How the media links run, and what holds a film up (2026-12-24)

**Nova, 2026-12-24:** "Make sure we're logging Jellyfin performance, and as with everything, finding
bugs/improvements and contributing upstream where possible". And of one episode: "getting mad choppy".

**Status:** built. The first logger (a script on the laptop, the same night) ran before this; §5 says
how this one takes over. The logger and §5.3 are on since 2026-12-24; the box's part waits for a deploy.

## 1. What each part knew before

A film goes B2 → the mount on the Jellyfin computer → Jellyfin (as it is, or converted) → the home
line out → the tunnel → n3xu5's box → the viewer.

| Part | Kept already | Missing |
|---|---|---|
| Jellyfin 12.4 | who played what and when (its activity log; kept for good unless its clean-up task has a time, `OPERATOR-BLIND.md` §5); a log per conversion, 3 days, with file names and the conversion's speed; answers slower than 500 ms | whether the film kept moving for the viewer |
| The mount (rclone) | errors, in the journal | how fast it read |
| The tunnel | that it is up; the kernel's own counts, while it lasts | those over time |
| Caddy | nothing per request | (left so: `docs/LOGGING.md`) |
| n3xu5d | bytes by link and month | how long answers took |

Jellyfin moves a stream's position on by itself between a player's reports, so a stuck film looks as
if it plays. The logger takes that off again (`mark` in `deploy/media-perf.py`).

## 2. The Jellyfin computer: `deploy/media-perf.py`

Every minute it looks at Jellyfin's sessions five times, ten seconds apart, and writes one line per
stream: the app, the way it is sent and why, the source (`hevc-10bit 1080p 2.4M ac3-6 subrip`), what
is sent, the conversion's speed, **seconds watched and seconds held up**, load, GPU, what
films sent (through the tunnel, and to viewers at home), what the whole computer sent, the tunnel's delay and data sent twice, mount errors, and how long the public
address took to answer. With nothing on, one line every quarter of an hour.

**No title, account, device name or address is kept.** The source's shape takes the title's place: it is
what decides whether a film has to be converted. The one name that's kept for a moment is a hash, in
`last.json`, written over every minute. Jellyfin's own log and activity list still say who watched
what; that's the owner's to see and to shorten, in Jellyfin's dashboard.

```
media-perf.py report        # the last 7 days, in plain words
media-perf.py report 30
```

For every minute a stream was held up, the report names the likeliest cause: B2 failed, converting was
slower than playing, something else was uploading, the line was losing data, the address didn't answer,
or nothing on this side (the viewer's own connection; a pause under ten seconds or a skip back look
the same).

## 3. The box: `media::perf`

n3xu5d counts, by link, **week** and kind of request (converted film, film as it is, subtitles, picture,
page): how many, how long to the first byte, how many took over a second, how often the member's machine
went quiet for two seconds or more halfway and for how long, and how many failed. Only time spent waiting
for the member's machine counts, so a slow phone doesn't look like a slow Jellyfin. The link's owner sees
four weeks of it on `/watch`, under **How it's running**; a year is kept (`media_perf`, migration 0045).

A week rather than a day, because a link can have one viewer: which evenings someone watches isn't
n3xu5's to keep.

## 4. Out of a film's way: `scripts/watching.py`

That night's episode stopped every few seconds while a deploy sent its image to the box over the same
home line. On a stand-in for the line (18 Mbit/s up, 125 ms there and back, a modem that queues
1.5 s; the laptop pacing with cubic), fetching three seconds of film took:

| | seconds, five in a row |
|---|---|
| nothing else on | 0.9 to 1.0 |
| an upload at full speed | 2.3, 2.4, 3.2, 3.8, 4.1 |
| the same upload through `watching.py pipe` | 0.7 to 1.0 |

`deploy/redeploy.sh` sends its image and the Craft apps through it (4 Mbit/s while something is playing,
full speed as soon as nothing is), and waits for the film to end before the swap, which stops n3xu5d.
`WATCHING=ignore deploy/redeploy.sh` goes ahead regardless. `scripts/gate.sh` and the image build run at
the lowest priority. The helper learns only whether something is playing, and does nothing on a computer
with no Jellyfin key.

**Another repository** can use it from a checkout of this one: put `nice -n 19` before a build, and
`| …/n3xu5-rs/scripts/watching.py pipe |` in an upload.

## 5. Turning it on (each waits for Nova's yes)

1. **The logger,** on the Jellyfin computer. Put `deploy/media-perf.py` where the first one's timer runs it
   and add `Environment=MEDIA_LINK=https://media.<handle>.n3xu5.art` to its service (a run takes 50 seconds;
   the minute timer waits for it). It writes `perf-YYYY-MM.tsv`. The first logger's `perf.tsv` holds titles:
   delete it, or keep it.
2. **The box:** ships with a deploy, like anything on `main`. Migration 0045 is one new table.
3. **BBR,** on the Jellyfin computer (§6, row 1):
   ```
   printf 'net.core.default_qdisc=fq\nnet.ipv4.tcp_congestion_control=bbr\n' | sudo tee /etc/sysctl.d/60-bbr.conf
   sudo sysctl --system
   systemctl --user restart media-tunnel.service   # stops what's playing for a few seconds
   ```
   To undo it, delete the file, `sudo sysctl -w net.ipv4.tcp_congestion_control=cubic`, restart the tunnel.

## 6. Found so far

| # | What | Whose | State |
|---|---|---|---|
| 1 | On a long line that loses a little data, Linux's usual way of pacing (cubic) slows the tunnel to a crawl. Stand-in line, 125 ms and 0.5% lost: **1.5 Mbit/s with cubic, 17 to 19 with BBR**, and three seconds of film took up to 5.7 s against 1.3 s. With BBR, a full-speed upload beside it did no harm either. The tunnel's own count that night was about 0.5% sent twice. | setting, on the Jellyfin computer | on since 2026-12-24 (§5.3); a new upload test is to come |
| 2 | A deploy's upload starved the stream | ours | done: §4 |
| 3 | HEVC and 10-bit HEVC are decoded by the processor: Jellyfin ticks only H.264 and VC-1 for the graphics card on a new server | setting (Dashboard, Playback, Transcoding) | Nova's to tick |
| 4 | Jellyfin on the web picks its own quality from a short speed test and keeps the answer for an hour, so one bad moment lowers the picture for an hour | setting, by the viewer: choose a quality by hand. Row 1 should make the test come out right | known upstream behaviour |
| 5 | Firefox can't play AC3 sound, so those films are converted. The apps play it. | none | — |
| 6 | The help under "Failed login tries before user is locked out" says that 0 means five tries for administrators; the server makes it three for everyone, and saves it as 3 | upstream: jellyfin-web (words) or jellyfin | facts in `upstream/jellyfin/0001-lockout-help.md` |
| 7 | "The default lockout never locks an account": true, and documented. New accounts get -1, which means off; 3 locked one after three tries on 12.4 | none | set a number per account |
| 8 | `api_key=` in an address is refused on 12: on purpose, old sign-in ways are off since 12.0 (`ApiKey=` works) | none | known upstream (jellyfin-tizen#441, jellyfin-plugin-reports#117) |
| 9 | The logger's first day (12-24) read the wrong connection while a film was on: ssh's own to Jellyfin, inside the computer, not the tunnel's. So `out_mbps` said 0, the film itself was taken for another upload, and `rtt_ms`, `cwnd` and `resent_pct` were no use. It happened before and after the link moved to n3xu5 sign-in: both ways use the same tunnel | ours | fixed. Lines with a film from before the fix have those four columns wrong |
