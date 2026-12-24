# Media: Nova's encrypted Jellyfin library, and members' own Jellyfins (design draft, 2026-11-11)

**Status:** draft for review, not built. **Research caveat:** the body was written without web
access, so its external facts were from memory. They were checked on 2026-11-11 against the
vendors' own pages: **read "Fact-check" at the end first**, since it corrects the storage price,
the transaction pricing, the sign-in plugin and the relay wording. Where the body and that section
disagree, that section wins. Local facts cite file paths.

**Built, 2026-12-01 (problem A, for Nova only):** Jellyfin runs on the laptop (`n3xu5-STREAM`,
12.4, port 8096), the laptop being a n3xu5 node (AGENTS.md rule 12), so Q1 is "the laptop" and Q3 is
"only her, for now". The library goes to `b2crypt:media/` (the laptop archive's crypt key and
bucket, `n0v4-n3xu5-vault/video/`; names and folder names encrypted) by `~/DevOps/bin/media-b2.sh
upload`, pulled from the Lexar on `n3xu5-stick` over SFTP with a read-only key
(`restrict,command="internal-sftp -R"`), so the crypt key never leaves the laptop. The Lexar's
layout changed since the 10-09 index: an AV1 re-encode (SVT-AV1, CRF 33, Nov 9–10) moved each
finished film to `Resources/Media-AV1` and removed its original, and stopped partway through one; TV wasn't converted.
The library is the union of `Media-AV1/Video/Movies`, `Media/Video/{Movies,TV}` and
`Videos/{Movies,TV}` (about 880 GB), Movies first. **12-02: the upload runs on the stick, not the laptop.** The laptop's
screen is broken and the stick is Nova's daily machine; pulling over SFTP stalled (stick to laptop
to B2, both legs slow: 0.14 Mbit/s). On the stick, `media-b2.sh run` reads the Lexar locally and
uploads through Mullvad. (Running rclone under `mullvad-exclude` was tried first: the stick's
Mullvad blocked it and every B2 connection timed out, so it is opt-in, `MEDIA_MULLVAD_EXCLUDE=1`.) The stick's disk isn't encrypted, so its rclone config is
(`rclone config` password, typed once per run, held only in memory). Started by Nova in tmux, capped at 12 Mbit/s by day and 28 overnight on her 35 Mbit/s line
(about five days). Jellyfin reads it through
`~/.config/systemd/user/media-b2-mount.service`: read-only at `/srv/media`, group `jellyfin`
only, 6 GB cache (the laptop's disk is tight). *Agent's choices:* one crypt key, not a second
one, since both live on the same laptop and a second only doubles what must be backed up; no
bucket-scoped read-only B2 key yet (that is a console step, later). The Lexar's copy is freed only
after `media-b2.sh check` reports 0 differences **and** the crypt password is in
`Passwords.kdbx`. Problem B (members reaching their own Jellyfin) is unchanged below.

**Problem B was decided again on 2026-12-24** (Nova: a normal link, n3xu5 logins, no app to install
on the devices that watch): **`MEDIA-LINKS.md` replaces section 2, 2.5 and the "B" half of section 3.**
"No video through our box" is given up knowingly: behind a home router, a normal link means the box
carries it.

**Nova's goal:** media encrypted and name-obfuscated in B2, served by a Jellyfin she controls;
and members reaching their own home Jellyfin through `<handle>.n3xu5.art` with the least video
crossing our box.

## 0. Local facts used

- Library: `~/Documents/Vault/60-media/media-library-index.md` (made by `/home/n0v4/DevOps/bin/media-index.py`,
  2026-10-09): 773.2 GB, TV 485.9 GB, Movies 287.3 GB. Not backed up anywhere yet.
- `~/Documents/ARCHIVE-MANIFEST.md`: the laptop archive is in `b2crypt:laptop-2026-11/` (rclone crypt,
  file names encrypted); the only known key copy is in `~/.config/rclone/rclone.conf` (not opened).
- `docs/design/STORAGE.md`, `docs/design/DOMAINS.md`, `deploy/member-sites.sh`,
  `crates/web/src/user_pages.rs`, `docs/SSO.md`, `docs/TEST-DEPLOY.md` (box: 4 vCPU, 8 GB, Headscale
  behind Caddy; bandwidth cap not stated), `tasks/00-RESTACK.md` (budget under $50).

## 1. Problem A: her own library, encrypted in B2

### 1.1 Cost (B2 side; all unverified, check https://www.backblaze.com/cloud-storage/pricing and https://www.backblaze.com/cloud-storage/transaction-pricing)

From memory: storage about $6/TB/month; egress free up to 3x the average stored data per month,
then about $0.01/GB; Class A calls free; Class B and C about $0.004 per 10,000 after a small
daily free allowance. Cloudflare and some other partners have free egress to B2 (Bandwidth
Alliance); I would not build on it, because we are leaving Cloudflare (STORAGE.md, D-1).

| Library | Storage | Egress (watching ~100 GB/mo) | API calls | Monthly |
|---|---|---|---|---|
| 500 GB | about $3 | free (under the 3x rule) | cents | about $3 |
| 1 TB | about $6 | free | cents | about $6 |
| 2 TB | about $12 | free | cents | about $12 |

Hers is 773 GB: about $4.60. Watch the first library scan: with trickplay or chapter images on, Jellyfin reads much of every
file. Turn those off.

### 1.2 Where it mounts, and what each choice costs

| Option | Decryption happens | Video crosses our box? | CPU/RAM | Fit |
|---|---|---|---|---|
| Jellyfin + `rclone mount` on the VPS | on the VPS | **yes, all of it** | 4 vCPU, 8 GB shared with n3xu5d, Gitea, Matrix, Headscale; no GPU | poor |
| Jellyfin + `rclone mount` on a machine at home or her parents' | on that machine | no (B2 to home to player) | any small x86 box, 4 GB is enough for direct play | **best** |
| Both: home mounts, VPS only a redirect | home | no | same | see section 2.5 |

Rule: **direct play only.** No GPU on the VPS; software transcoding is a few cores per 1080p stream (rough, unverified). Disable transcoding for every user; remux odd files once, offline.

## 1.3 rclone settings that matter (https://rclone.org/commands/rclone_mount/, https://rclone.org/crypt/ , unverified details)

- `--vfs-cache-mode full` (or `writes` plus large read-ahead): needed for reliable seeking.
  `off` and `minimal` re-open the remote on every seek.
- `--vfs-read-chunk-size 64M --vfs-read-chunk-size-limit 1G`: ranged reads that grow, so a seek
  costs one ranged GET, not a whole file.
- `--vfs-cache-max-size 100G --vfs-cache-max-age 48h`: bounded disk; recently watched episodes
  stay local and are not billed twice.
- `--read-only` on the mount: Jellyfin never writes to media. Use a separate key for uploads.
- crypt is seekable: it encrypts in 64 KiB blocks, so a seek maps to a block range.
  Overhead is a tiny fraction of a percent.

### 1.4 What B2 sees, and what rclone crypt leaks

| Setting | Hides | Leaks |
|---|---|---|
| `filename_encryption = standard` | file names | name length roughly; identical names encrypt the same within one directory path |
| `directory_name_encryption = true` | folder names | **directory tree shape**: how many files per folder, depth |
| `obfuscate` | weak; just a rotation, not real encryption | do not use it |
| Content | everything in the file | **exact file size** (plus a fixed small overhead), upload and read times, which objects are read together |

Size is the real leak. A 4.2 GB file and a 47 GB file are distinguishable, and sizes of known
releases can be matched to titles. Time-of-read tells B2 you watched object X last night. It
cannot tell them the title, only the size fingerprint.

Fixing it: (a) `rclone chunker` splits files into equal parts (hides little), (b) pad files into
size buckets as STORAGE.md does for objects: about 0.5 GiB average per file, so under 60 GB
for 109 entries, about $0.35/month, but plain rclone mounting no longer works; we would need our
own reader. My view: accept the leak for now.

### 1.5 Where the key lives, and "operator-blind"

The crypt password and salt must be on whichever machine mounts. That machine, and anyone with
root on it, can read the library. So:

- Mount on the VPS: **we, the operator, can read it.** Not operator-blind.
- Mount at her home: only she can; our box never holds the key. This also matches the rule that
  the VPS should not hold member-readable secrets.
- Use a dedicated B2 bucket and an application key limited to that bucket and, for the mount, to
  read-only (`readFiles`, `listFiles`). Uploads use a different key kept on her laptop.
- Keep the crypt password in `Passwords.kdbx` as well; the manifest says the rclone config is
  the only known copy.

### 1.6 Copyright and abuse, one paragraph

This is her own library for her own use, streamed to herself. That is a personal-use posture,
not legal advice, and the rules differ by country (unverified). Sharing changes it: giving
friends access is distribution in many places, and anything served from or through n3xu5's
machines makes the co-op a party. If friends join her library, it should be at her home node, on
her responsibility, never routed through our box, and not offered as a co-op feature.

## 2. Problem B: members' own Jellyfin at home

| Option | Video crosses our box? | Member sets up | We can see | Failure modes |
|---|---|---|---|---|
| 2.1 DNS only (A/CNAME to home, dynamic DNS) | **no** | port forward, dynamic DNS client, own TLS | the DNS record | CGNAT or no public IP; IP exposed; home outage |
| 2.2 Headscale mesh (WireGuard, NAT traversal) | mostly no; relay fallback | Tailscale client on server and on every viewing device | node names, IPs, when they connect | relay fallback; members need the client app |
| 2.3 Caddy reverse proxy on our box | **all** | nothing beyond a tunnel to us | everything unencrypted at Caddy | our bandwidth and CPU; legal exposure |
| 2.4 Tunnel (Cloudflare Tunnel, rathole, frp) | via Cloudflare, or via our box | cloudflared or client | depends | terms of service; our box |
| 2.5 Hybrid: connect page + direct address + SSO | **no** | Jellyfin plus option 2.1 or 2.2 | who signed in, when | needs a reachable address anyway |

### 2.1 DNS only

`<handle>.n3xu5.art` is a CNAME to the member's dynamic DNS name (or an A record). For TLS, the
member runs their own ACME client. To avoid us holding their certificate: we publish
`_acme-challenge.<handle>.n3xu5.art CNAME _acme-challenge.<their zone>`, and the member answers
DNS-01 in their own zone. Zero video through us.

Our wildcard `*.n3xu5.art` (`deploy/member-sites.sh`) serves pages from our box (`crates/web/src/user_pages.rs`). A per-handle record overrides it, so that handle's page stops being served. A sub-name such as `media.<handle>.n3xu5.art` avoids that (open question 4); it is two labels deep, so the member's own certificate covers it.

Failure modes: carrier-grade NAT makes it impossible; the home IP is public; Jellyfin sits
on the internet, so it must be kept patched.

### 2.2 Headscale mesh

The member's Jellyfin host and each viewing device join our Headscale. Traffic is WireGuard
peer to peer when NAT traversal works. Our box does the control plane (tiny) and optionally DERP
relay. The tailnet already exists: `docs/TEST-DEPLOY.md` lists Headscale behind Caddy.

When does it relay? From memory (unverified; https://tailscale.com/kb/1257/connection-types and
https://headscale.net/): when both sides sit behind hard (symmetric) NAT, or UDP is blocked.
Typical home-to-phone paths succeed directly most of the time; I do not have a figure. A relayed
video stream at 10 Mbit/s is about 4.5 GB an hour through our box. To cap it: run **no DERP** on
our box (use only Tailscale's public DERP map, if Headscale lets us; unverified), which means
failed direct paths simply fail instead of loading us, or limit DERP by `tc` shaping on that
port. Headscale ACLs cannot tell video from other traffic.

Downside: every viewer needs the client, TVs included, and members share one tailnet, so ACLs
must keep each to their own nodes (test; unverified).

### 2.3 Caddy reverse proxy

All video crosses us: about 4.5 GB an hour per 10 Mbit/s stream, in and out. I did not find the box's bandwidth cap (unverified). Baseline to avoid.

### 2.4 Tunnels

- **Cloudflare Tunnel:** video goes through Cloudflare's proxy. Their self-serve terms have long
  restricted serving mostly non-HTML content (video, large files) through the CDN unless it uses
  Stream, R2 or a similar paid product (unverified: check https://www.cloudflare.com/service-specific-terms-application-services/
  and the Self-Serve Subscription Agreement, section on "Content Delivery Network"). Jellyfin
  through Tunnel is a known grey area. It also contradicts the restack's move off Cloudflare.
- **rathole or frp on our box:** all video crosses our box (same as 2.3), but the member needs no
  open port, so it fixes CGNAT. Only as a capped fallback.

### 2.5 Hybrid: a connect page and SSO

Our box answers only `<handle>.n3xu5.art/jellyfin` (a few KB): sign in with n3xu5, then hand
the client the direct address (2.1 or 2.2). Video never touches us.

Sign-in: the Jellyfin SSO plugin (repo `9p4/jellyfin-plugin-sso`) supports OIDC, as far as I
remember (unverified; check https://github.com/9p4/jellyfin-plugin-sso for its state, version
and whether it is maintained). `docs/SSO.md` says our IdP is standard OIDC with authorization
code and PKCE, so it should fit as a client. Caveat: native Jellyfin apps may not use the web login and may still need a local password
(unverified; test before promising).

## 3. Recommendation

**A:** Jellyfin on a small machine at home (or her parents'), not on the VPS. A read-only
`rclone mount` of `b2crypt:` with `--vfs-cache-mode full`, 100 GB cache, direct play only,
`filename_encryption = standard`, directory names encrypted, a bucket-scoped read-only key.
Accept the size leak for now. About $5 a month for her 773 GB (unverified prices).

**B:** DNS only (2.1) for members with a reachable address, with TLS from the member through a
`_acme-challenge` CNAME; Headscale (2.2) as the path for members behind CGNAT, with our DERP off or
capped. Add the connect page and SSO (2.5) later. No video through Caddy.

**Weekend slice (A only):**
1. Create a new B2 bucket and a read-only application key in the console (Nova).
2. Copy the Lexar's `TV` and `Movies` into the crypt remote with `rclone copy --transfers 4`
   (a new remote path, not `laptop-2026-11/`).
3. On the home machine, mount read-only, install Jellyfin, add the mount as a library, turn off
   transcoding, trickplay and chapter-image extraction.

**Done when:** `rclone cryptcheck <lexar path> b2crypt:media` reports 0 differences; `rclone lsf`
on the raw B2 remote (no crypt) shows only gibberish names; one film plays with a seek to the
middle in under 5 seconds from a second device, with the Jellyfin dashboard showing "Direct Play";
and `~/Documents/Vault` has a note with the cache size, month-one B2 bill and bytes through
the VPS (expected 0).

**Rough monthly cost:** about $5 to $12 B2 for 773 GB to 2 TB, plus the home machine's power. Nothing on the VPS.

## 4. Open questions for Nova

**Decided 2026-11-12, D-41:** 4, `media.<handle>.n3xu5.art`; 6, the size leak is accepted for a personal library. The rest are facts only Nova knows.

1. Where will her Jellyfin run: her house, her parents' house, or the VPS? (This decides
   everything in section 1.2.)
2. Is 773 GB the whole library, or will it grow towards 2 TB?
3. Will friends or family watch her library, or only her?
4. Do members get `<handle>.n3xu5.art` itself repointed at home (losing their page there), or a
   sub-name such as `media.<handle>.n3xu5.art`?
5. What is the VPS's monthly bandwidth allowance, and is a DERP relay acceptable at all?
6. Does she want the file-size leak closed (padding, own reader), or is it acceptable?

## Fact-check, 2026-11-11 (a Haiku subagent reading each page; numbers worth one look by eye)

| Claim in the body | What the source says | Source |
|---|---|---|
| B2 storage "about $6/TB/month" | **$6.95/TB/month.** So 500 GB is about $3.50, 1 TB $6.95, 2 TB $13.90, and the 773 GB library about **$5.37**, not $4.60 | backblaze.com/cloud-storage/pricing |
| Egress free up to 3x stored, then $0.01/GB | Confirmed (3x the month's average storage) | same |
| Class B and C calls about $0.004 per 10,000 | **Not confirmed.** The transaction page as fetched lists classes A, B and C as free and only class D as charged. Check by eye before budgeting a library scan | backblaze.com/cloud-storage/transaction-pricing |
| Free egress from B2 to Cloudflare | Confirmed: free egress to partner CDNs, Cloudflare listed | pricing page |
| rclone crypt hides names, not sizes | Confirmed. Modes: standard, obfuscate (weak), off; directory names encrypted by default; sizes visible to within 16 bytes; **modification times are stored in the clear**; the directory tree's shape stays visible | rclone.org/crypt/ |
| `rclone mount --vfs-cache-mode full` for seeking | Confirmed. The body's chunk and cache sizes are choices, not defaults (defaults: 128 MiB chunks, cache age 1 h, no size limit) | rclone.org/commands/rclone_mount/ |
| Cloudflare forbids video through its proxy and Tunnel | The CDN section (updated 2026-09-28) says video and large files need a paid product such as Stream, unless Enterprise. **Nothing found about Tunnel specifically**, and R2 isn't named there | cloudflare.com/service-specific-terms-application-services/ |
| The Jellyfin SSO plugin supports OIDC | It does, **but the repository was archived on 2026-05-12 and is unmaintained**, and its README says it works with the web interface and Quick Connect clients only. **So §2.5 and §3 need another plan for sign-in:** leave Jellyfin's own accounts in place and use the n3xu5 "connect" page only to hand over the address, or look for a maintained fork before building on it | github.com/9p4/jellyfin-plugin-sso |
| "Run no DERP, if Headscale lets us" | Headscale's embedded relay is **off by default**; keep it off. Its ACLs default to allow-all, so isolating members from each other has to be written explicitly, and that wasn't confirmed with an example. Read from a mirror of Headscale's docs, not the official site | Headscale docs (`ref/derp.md`, `ref/acls.md`) |
