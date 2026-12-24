# Members' own Jellyfin at a normal link, with n3xu5 logins (design and as built, 2026-12-24)

**Status:** built, off until `[media]` is in the server's config. Replaces problem B of `MEDIA.md`.

**Nova, 2026-12-24:** "The whole point of this was me accessing my Jellyfin instance thru n3xu5 from
any device (using n3xu5 logins), being able to add accounts for friends and family that access my
library, and (hopefully) other users being able to forward their own Jellyfin instance thru the same
link (they can figure out library/instance hosting themselves but the annoying part is trying to have
a normal link to log into)".

## 1. The shape

```
a phone, TV or browser ──https──▶ Caddy ──▶ n3xu5d ──private network──▶ the member's Jellyfin
        media.<handle>.n3xu5.art              the gate (§3)               at home, their files
```

- **The address** is `media.<handle>.<co-op>` (D-41). It is a host under the member-sites catch-all, so
  Caddy needs no new block: `/tls/ask` says yes to it while the link is on, and n3xu5d answers it.
- **The films stay at home.** n3xu5 streams what a viewer asks for and keeps none of it. It does carry
  it: every byte watched away from home comes in to the box and goes out again.
- **Nothing is installed on the Jellyfin,** and nothing on the devices that watch but a Jellyfin app,
  if they want one.

### What it costs, plainly

- **Bandwidth.** A 10 Mbit/s film is about 4.5 GB an hour in and 4.5 out. The home line's upload is
  the first limit (Nova's laptop measured 18 to 24 Mbit/s: two or three films at once). The box's own
  monthly allowance isn't written down anywhere yet. `/watch` shows each link's month to its owner and
  to the operator, and `[limits.media]` caps speed; there is no cap unless the operator sets one
  (Nova, 12-23: the only limits should be hardware capacity; abuse limits are the operator's).
- **Copyright.** Films someone else is allowed to watch at home become copies n3xu5 carries. For Nova
  watching their own library that is one person's question. When friends watch, or members share
  theirs, the co-op is passing along copies it may have no right to, and it is the co-op's address a
  rightsholder would write to. The operator can turn any link off at once, and a hold (CP-11) on
  everything of a member's takes it down. Whether to open it to members is Nova's to decide.

## 2. Who is who

- The **owner** is a member. They connect their Jellyfin by typing a code n3xu5 shows into it, signed
  in as its administrator (Jellyfin's Quick Connect). n3xu5 trades that for a session, makes itself an
  API key with it, ends the session, and seals the key (`auth::sealed`, bound to the row). No key or
  password is ever typed or shown. That same step proves the Jellyfin is theirs.
- **People** are added by handle, or by a link that works once for whoever opens it (for friends who
  have no n3xu5 account yet). n3xu5 makes each an ordinary Jellyfin account with a password nobody
  knows, hidden from the sign-in screen, locked after ten wrong passwords; or the owner picks one that
  is already there. What each may see is set where it always was, in Jellyfin's dashboard.
- Removing someone shuts them out of the address at once, stops what they were playing, and deletes the
  account n3xu5 made. If the owner also lets Jellyfin's own passwords in and the account was there
  before, it can still sign in; `/watch` says so.

**What the owner trusts n3xu5 with:** a Jellyfin API key manages the whole Jellyfin (Jellyfin has no
smaller one), so whoever runs n3xu5's server could use it. `/watch` says so before connecting.
**What people trust the owner with:** the owner's machine sees what they play, and the page at the
address is the owner's. It never sees their n3xu5 password or session (§4).

## 3. The gate (`media::proxy`)

Jellyfin was not built to stand on the open internet by itself. Measured on 12.4: it serves a film's
whole file to anyone who knows its id, with no sign-in (`GET /Videos/<id>/stream`), and it takes
password guesses from anywhere. So nothing passes unless:

| The request | Passes when |
|---|---|
| finding the server and starting to sign in (`/web/…`, `/System/Info/Public`, Quick Connect's own steps, a short list) | always, at a limited rate |
| anything with a session | Jellyfin says the session is live (asked at most once a minute) **and** its account belongs to someone on the link |
| a stream or picture with no session | the same address made a signed-in request within the hour. Android TV's player and every `<img>` need this |
| a password, unless the owner allows them | never. Then also at a limited rate |
| the event socket (a WebSocket, which Jellyfin opens on any path) | only with a session, as above |
| the setup wizard, a password reset, a restart, an API key | never. Jellyfin lets any account restart it from its own network, which is where every request here comes from |

Paths are read the way Jellyfin's router reads them (decoded once, any case, old prefixes), and one
that could mean something else there than here is refused. A request with two different sessions is
refused. Cookies pass in neither direction, and a member's machine can't clear n3xu5's either
(`Clear-Site-Data`). A film can take two hours to send, so taking access away also ends what is being
sent: removing someone, turning a link off, a hold, closing an account. Streams with no session are
ended too, whoever they are for, so someone else's television may have to press play again. Where requests go is an address the operator typed, inside
the operator's networks (`[media] networks`, the tailnet by default), so the link can't be turned on
anything else on the box. Moving an address drops the key: it goes only to the machine it came from.

## 4. Signing in (`media::signin`, `apps::watch`)

Jellyfin has no OpenID Connect of its own, and its apps can't show another site's sign-in. What every
current app has is **Quick Connect**: the app shows six digits, and someone already signed in approves
them. n3xu5 does the approving.

- **In a browser,** `media.<handle>…` asks Jellyfin for a code itself, goes to `/watch/in/…` on the
  co-op site (which signs the member in at the IdP if it must), comes back with a grant, and lands in
  Jellyfin. No code is seen. The grant works once, for two minutes, and only with the secret of the very
  code it was made for, which never left that tab: a code someone else started, sent as a link, signs
  nobody in.
- **In an app,** Jellyfin's sign-in screen has a "Sign in with n3xu5" button. It shows a code and opens
  the phone's own browser to approve it (the member's session, password manager and passkeys are
  there), then signs itself in. RFC 8252's shape: no n3xu5 password in an app's window.
- **On a TV,** pick Quick Connect and enter the six digits at `n3xu5.art/watch` on a phone.

Approving by hand can be abused by getting someone to approve a stranger's code (RFC 8628 §5.4), so the
page says which app and device asked, how long ago, and whether from the same network, and asks.

**Ways not taken.** *LDAP:* members' n3xu5 passwords would be typed into, and pass through, other
people's home servers, and skip the second factor. *The SSO plugin:* archived 2026-05-12, its forks
kept by single people, web only. *A sign-in wall in front of everything:* no Jellyfin app can pass one.

### Which apps (read in their source 2026-12-24, and what was run)

| App | Way in | Checked |
|---|---|---|
| Browser | the button, or nothing at all | run: Chromium against Jellyfin 12.4, to a playing film |
| Android | button on the sign-in screen, or Quick Connect | the same web view flow run in Chromium; **not on a phone yet** |
| Android TV, Roku | Quick Connect | source read; **not run** |
| iPhone and others | Quick Connect | **not checked** |

## 5. The operator

`[media]` in `n3xu5d.toml` turns it on; without it `/watch` and the addresses are 404. `networks` is
where members' Jellyfins may be; `hosts` names single addresses that may be used too, for a tunnel
that ends somewhere else on the box (`caddy:8097`). An admin gives a member an address on `/watch`, sees every link and
its month, and can turn one off, which its owner can't undo.

## 6. Members' own, with nobody's help (`media::tunnel`, `bins/n3xu5-link`)

A member runs `n3xu5-link` beside their Jellyfin with a key from `/watch`. It keeps a few connections
to n3xu5 waiting; n3xu5d takes one when it needs to reach that Jellyfin, and the program joins it to
the one address it was started with.

- **Nothing to open at home:** it calls out over HTTPS, an HTTP/1.1 `Upgrade` that Caddy passes on as
  it does a WebSocket.
- **n3xu5 reaches one port and nothing else.** The program decides where a connection goes. Nothing
  n3xu5 says can name another address, so whoever ran n3xu5's server still couldn't look around a
  member's home through it.
- **The key** is 256 random bits, shown once and kept as a hash. A new one turns the old program away
  and ends what it was carrying. Whoever holds it stands in for that Jellyfin: they are sent what n3xu5
  and viewers send it, n3xu5's Jellyfin key and viewers' Jellyfin sessions among it. So after a leak,
  a new key isn't all: connect again (which replaces n3xu5's Jellyfin key) and sign devices out in
  Jellyfin. `/watch` says so.
- **A member's program is a stranger's program.** It has to say it is there no faster than it should,
  has `[limits.media] requests_per_link` requests open at most, and can hold up nobody's link but its own.
- **Speed:** each connection is its own, so a film runs at the speed of the line. A burst (a page of
  posters) says how many more it wants, and the program opens them.

Caddy closes upgraded connections when its config is reloaded, so a reload stops films on these links
until the player asks again; `stream_close_delay` in the catch-all would let them finish.

`[media] members = true` lets any member set one up. It is off until Nova says so (§1's costs).
Without it, an operator can still give one member a link that calls in, by leaving the address empty.

**Ways not taken.** *SSH's reverse tunnels* (what Nova's laptop uses): each member would need a key on
the box's own SSH, which can't be held to one socket each. *Joining the tailnet:* another service, a key
to hand out and a program that wants to be the computer's VPN. *HTTP/2 streams over one connection:* two
flow controls to tune against one line, and one more crate, for what a few connections do.

## 7. What is kept

`media_links`, `media_people`, `media_invites` (a hash), `media_usage` (bytes by link and month).
Never who watched or what, on disk or in a log. In memory, for at most an hour: which addresses have
used which link. The export has a member's own side (`watch.json`). A computer that calls in is known by the hash of its key. Deleting an account deletes its
link, takes n3xu5's key out of their Jellyfin and deletes the accounts n3xu5 made for them in others',
where those Jellyfins are on to be told.

## 8. Left to do

1. **Handing the program out:** `n3xu5-link` is built from source today. Before members use it, it needs
   builds to download (Linux, Windows, macOS, a container image).
2. A film's own address is cached by nobody on purpose; if posters over a slow line hurt, cache those.
3. When Jellyfin gets OpenID Connect of its own (jellyfin discussion 16470), use it.

## 9. Checking it by hand

Against a real Jellyfin, since the tests use a stand-in: `docker run jellyfin/jellyfin`, an n3xu5d in
test mode with `[media] networks = ["127.0.0.0/8"]`, then: connect it with a code; add a member; open
the address in a browser as them and play something; ask for a code with the app and approve it; open
`/Videos/<id>/stream?static=true` from another address and get 401; remove them and get 401.

## 10. Proposed: an invitation in one tap (2026-12-24, not built)

Nova, 12-23: people who are sent a link mostly want the shows to work, not another account, but each
login should still be a n3xu5 account they can use later.

**Today,** walked in Chromium at a phone's size, from an invitation to a film's page, with no account:
the invitation; the sign-up form (four fields, a PGP key among them); a welcome page; *back to the
message to open the invitation again*; the invitation again; sign-in (handle and password again); Join;
the Watch page; Jellyfin. Seven screens before Jellyfin, six fields shown, seven taps. A TV adds
Jellyfin's address, Quick Connect, and two more screens on the phone.

**Proposed.**

1. Nova types who it is for ("Sam") and makes the link.
2. Sam opens it. One screen: *"Nova shared their films with you, Sam."* One button: **Start watching**.
   Under it, in plain sight and not in small print: *this also makes you a n3xu5 account called sam,
   which only watches until you finish it. Tapping agrees to the terms; you need to be 16.* A
   **change** link for the name.
3. Jellyfin opens.

For a TV, the same screen has a second way, **On a TV**: the address to type, and a box for the six
digits. No Watch page, no second approval, because Sam started both ends a moment ago.

**The account** is a real one with no password (`split::NO_PASSWORD`, as accounts made through a
provider have), marked unfinished:

- It can open `/watch` and nothing else: no mail, forum, files, pages or sign-in to other sites. So it
  is worth nothing to a spammer, and what a lost link gives away is Nova's films.
- **Way back in:** Jellyfin's own session doesn't run out, so mostly none is needed. If it is, Nova
  presses **Send a new link** beside Sam's name. That works only until Sam finishes the account, after
  which nobody but Sam can.
- **Finishing it** is one page: choose a password or a passkey, keep or change the handle, see the ways
  to recover it. Everything else opens then. A quiet line on `/watch` offers it, never before a film.

**What can't be skipped.** Sam has to be told there is an account and agree to the terms themselves:
Nova can't agree for them, which is why it is Sam's tap and not Nova's that makes it. The terms say 16.
Nobody checks, so Nova shouldn't send links to children: a child watches on a parent's sign-in.

**What it changes in the sign-in** (so it needs the separate review): a session opened by an invitation
in place of a password; the unfinished mark, refused everywhere but `/watch`; Nova's new links for
unfinished accounts. An invitation then *is* a way in, so it stays one use, is shown once, runs out,
and is spent by the button and not by opening it, or a chat app's preview would use it up.
