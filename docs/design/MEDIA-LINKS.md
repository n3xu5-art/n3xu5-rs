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

One question n3xu5 answers itself: `/System/Endpoint`, whether the viewer is on the Jellyfin's own
network. Always no. A Jellyfin that isn't told to trust the program in front of it (`KnownProxies`) thinks so of
everyone here, and its web player then takes 140 Mbit/s for granted instead of what it measured.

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

`media_links`, `media_people`, `media_invites` (a hash, and the first name its owner typed, until it is used
or runs out), `account_finishes` (a hash, for minutes), `media_usage` (bytes by link and month),
`media_perf` (how fast the member's machine answered, by link and week: `MEDIA-PERF.md`), `media_kids`
(a child's nickname, their limits, and how many minutes of the latest day are used).
Never what anyone watched, on disk or in a log, nor, a child's minutes aside, that they did. In memory, for at most an hour: which addresses have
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

## 10. An invitation in one tap (`apps::invite`, `join::finish`)

Nova, 12-23: people who are sent a link mostly want the shows to work, not another account, but each
login should still be a n3xu5 account they can use later. Before, someone with no account met seven
screens and six fields, a PGP key among them, between the link and Jellyfin.

**Now** the link opens one page: *"n0v4 shared their films and shows with you, Sam"* and **Start
watching**, which opens Jellyfin. The page says, above the button, that pressing it makes them a n3xu5
account and what it is called, that they agree to the terms and are 16 or older, and that the owner can
see what's played. Whoever watches is the one who presses, so nobody has an account they weren't told
of, and nobody agrees for them. For a TV or an app the same page has the address to type and a box for
the six digits. If the device asked from the same network it is let in at once; otherwise the page of §4
that says what asked comes first.

**The account is unfinished** (`users.unfinished`): real, with no password.

- **It opens `/watch` and nothing else.** `session::lookup` gives an unfinished account's session only to
  callers that ask for `Stage::Watch`, and only `/watch` does. Everywhere else it is signed out, so a new
  page is closed to it without having to know. Whatever role its row says, it is a plain member.
- **Whoever invited it can let it in again** with **Send a new link**, and so could open it themselves.
  That is why it goes on nobody else's Jellyfin and holds nothing else: members who share a calendar
  entry, a site or a project by handle don't find it, and it gets no mail.
- **It stays signed in** for `[limits.media] guest_days` in that browser. Jellyfin's own apps stay signed
  in by themselves.
- **Finishing it** is choosing a password (and another handle, if they like) at the IdP, where passwords
  are typed. A token good once and for 15 minutes gets them there from `/watch`. Every session, link and
  token from before stops, and from then on it is like any member's.
  What a guest's session writes says in the same statement that the account is still unfinished, so a
  request begun before can't land after.
- **Or it can be deleted,** from `/watch`, with its place in the Jellyfin.
- **One nobody can open** (signed out everywhere, and taken off the Jellyfin) is swept within the hour.

**The invitation** is spent by the button, not by opening the page, which chat apps do by themselves. One
`UPDATE` decides who was first. The page that won may press again for ten minutes, for a phone that lost
the answer; it proves itself with a value only that page was sent. If the Jellyfin can't make the account
there is no n3xu5 account either, and the invitation works again.

**Limits.** Where sign-up is closed (`[join] open`), an invitation can't make accounts, and says to sign in.
Where it's open, these accounts count toward `open_per_hour` and have open sign-up's quota.

**Children.** The terms say 16. A child watches on a parent's sign-in, or on a profile of theirs (§11).

## 11. Children's profiles (`apps::kids`, `media::kids`; `[media] kids`, off)

Nova, 12-23: children can have profiles, and the adult whose they are sets the limits and the timer.

**A profile is a Jellyfin account that belongs to an adult on the link.** It is not a n3xu5 account: it has
no handle, no password and no session on any n3xu5 site, so there is nothing for a child to change and
nobody a child can invite. n3xu5 keeps a name to call them by, the limits, and how many minutes of the
latest day are used. The adult says they are the child's parent or guardian, or have that person's OK.

**Signing in** is by Quick Connect: the child's phone or TV shows six digits, the adult types them at
`/watch`, and the page asks who the device is for. It never guesses, so a child's TV isn't let in as the
adult by habit. The adult's own login never goes on the child's device. A device they share has to be
signed out of the adult's account, which n3xu5 can't see to.

| limit | held by | how |
|---|---|---|
| age rating | Jellyfin | `MaxParentalRating`; what has no rating is hidden, whatever kind it is |
| libraries | Jellyfin | the ones the adult sees, and no rating above the adult's own, as of the last save |
| hours | the proxy | outside them films are refused; looking around isn't |
| minutes a day | the proxy | counted once a minute from Jellyfin's `/Sessions`; empty is no limit |
| no downloads | the proxy, and Jellyfin | a file on a tablet plays with nobody counting |

- **The count.** A minute counts when something plays that isn't paused. Two devices at once are one
  minute. The day turns at midnight where the child is.
- **The end.** With five minutes left the screen says so. At the end it says so again, the film is
  stopped, what was on its way is cut, and `PlaybackInfo` answers `NotAllowed`, for which apps have words. An app
  that can't show a message or be stopped runs dry instead. More minutes from the adult count at once.
- **Where the child is.** The site prints UTC and leaves zones to the browser (RS-91), but no browser is there when
  a film has to stop. The adult picks what time it is there, which is stored as minutes from UTC, so it is
  an hour out after the clocks change until they pick again. Doing better takes a time zone library, which
  is a new dependency and so the maintainer's to decide.
- **Nobody gets in through a child.** Their account can't approve someone else's code or set itself a password.
- **What it doesn't catch,** from someone who goes looking:
  - The count goes by what the app tells Jellyfin. A program written to stay quiet isn't counted, but is
    still cut when the hours end.
  - Jellyfin sends a film to whoever has its address, so a child who has one for a film above their rating
    can play it within their time. It is never on their screen to find.
  - An address with no session in it (§3) is the child's where only a child is. Where someone else has used
    the link within the hour too, it can't be told whose it is, and it plays.
  - A device at home, pointed at the Jellyfin's own address and not at the link, is told to stop once a
    minute and nothing more.

**It goes with its adult.** Removing them from the link, disabling or deleting their account, or turning
profiles off ends it; so does the adult, one at a time. A Jellyfin that is off when that happens keeps the
account, as with anyone removed, and the page says so. Where Jellyfin's own accounts may sign in, the adult's
**Remove** waits until it is on, so no child's account is left there without its limits. The owner of the Jellyfin sees each name beside its
adult's, and in Jellyfin what is played.

**What the site says of it** Nova approved (12-24): the terms let an adult make a profile for a younger
child, and the privacy page says what is kept. The terms promise a dated line on the front page when they
change, so that goes up with the deploy that carries them.
