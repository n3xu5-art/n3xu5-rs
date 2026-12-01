# Checking an instance instead of trusting it (design draft, 2026-11-11)

**Owner's question:** *"figure out how to improve code validation / operator blindness for
federated instances."* For Nova's review. Nothing here is built.

**Sources.** The body was written without web access, so its claims about outside tools were
from memory and are marked **(unverified)**. They were checked on 2026-11-11: **see "Fact-check"
at the end**, which wins where the two disagree. Re-check anything before it goes on a public
page. Claims about this repo were read in the files named.

## 1. Who is trusted for what today

"Operator" means whoever runs a given `n3xu5d`. For `n3xu5.art` that is Nova.

| Data | Who can read it today | Why (source) |
|---|---|---|
| **Files** (contents, names) | Operator, only by shipping bad JavaScript; the host and B2 see ciphertext | Encrypted in the browser under the UDK (`KEYS.md` §1). The JS comes from the server (`KEYS.md` §2.2, "whoever serves the JavaScript can read anything the page can"). B2 sealing is designed, not built (`STORAGE.md`, header) |
| **Files** (sizes, owner, timing) | Operator and host | Metadata (`STORAGE.md` §1, 00-RESTACK north-star table, "Metadata") |
| **Mail in** | Cloudflare sees it in passing; the operator can't read stored mail without the key | Email Routing hands it to `email-gate`, which encrypts to the member's key before posting to `/internal/mail` (`crates/web/src/mail_bridge.rs` header; 00-RESTACK D-2) |
| **Mail out** | Operator (the server encrypts the sent copy, so it sees it) and Resend; the recipient's server, as with all mail | REVIEW §3.2; 00-RESTACK D-6 (Resend during the hybrid phase) |
| **Password** | With JavaScript, the operator sees only the sign-in half. Without JavaScript, the server derives both and discards the password | `PASSWORD-SPLIT.md` ("The change", "Each flow") |
| **Keys on a device** | Operator, if the served JS is swapped | `PASSWORD-SPLIT.md` table row 3; `KEYS.md` §6 "The cost, plainly" |
| **Backups** | Nobody at B2; Nova holds the age key. Restore from B2 is still unproven | `AGENTS.md`/REVIEW §1.1 |
| **Logs** | n3xu5d logs no IPs; other services on the box are capped | `docs/LOGGING.md` |
| **Domain and DNS** | Cloudflare (DNS only, no proxy) | 00-RESTACK §1, "Not kept: the orange-cloud proxy" |

**What members are told is checkable today:** the warrant canary. `/canary` verifies a
clearsigned statement against one configured key on every view and says when it is overdue
(`crates/web/src/config.rs`, `CanaryConfig`; D-29). It says nothing about which code runs.

**What is not checkable today** (read in `justfile`, `deploy/Dockerfile`, `deploy/redeploy.sh`):
- `just image` builds in `docker.io/library/rust:bookworm`, a moving tag, with the host's
  `~/.cargo/registry` mounted and no path remapping. `--locked` pins crates.
- The runtime image runs `apt-get install` unpinned on `debian:bookworm-slim`.
- `static/` (all the JavaScript) is copied into the image. `redeploy.sh` insists on a clean
  commit, then builds on Nova's laptop and ships the image. No hash is published anywhere.
- Nobody but Nova can tell whether the running image is that commit.

**Federation today:** none. Matrix federation is off; the intended trust is "signed requests
and key fingerprints" (00-RESTACK north-star table). Signed requests exist for the mail bridge
(ed25519 over method, path, time, nonce, body hash, `mail_bridge.rs`).

## 2. The options

Cost to run assumes one small VPS, no special hardware. "Member does" means what a non-technical
member must do.

### 2.1 Reproducible builds, signed releases, a public hash record

- **Proves:** that a given binary came from a given commit, if anyone rebuilds it and gets the
  same bytes. Then "the code is the published code" is something a stranger can check.
- **Doesn't prove:** that the VPS is running that binary. It checks the artifact, not the machine.
  It also says nothing about whether the source is good.
- **Build cost:** medium. In practice Rust needs: a pinned toolchain (`rust-toolchain.toml`
  already pins 1.99.1, but the container image tag floats, so pin the image by digest);
  `--locked` (done); no host registry mount, so `cargo vendor` or a fetch from the lockfile
  inside the build; `--remap-path-prefix` so build paths stay out of the binary; no embedded
  timestamps (`SOURCE_DATE_EPOCH`); and a pinned base image for the runtime layer.
  `build.rs` scripts and proc macros can break determinism, so the first real test is two
  builds on two machines compared with `sha256sum`. General guidance: <https://reproducible-builds.org/docs/>
  **(unverified, not fetched)**. Whether our whole workspace builds bit-for-bit is **unknown** until
  tried.
- **Run cost:** nothing on the VPS. Rebuilds run elsewhere.
- **Member does:** nothing for the server. For the native client, run one verify command, or let
  the app check its own update.
- **Releases:** sign tarballs and the image digest with the same key class as the canary
  (OpenPGP, RFC 9580, already in `crates/pgp`). Publish `SHA256SUMS` plus a signature next to the canary.

### 2.2 Transparency logs and independent rebuilders

- **Proves:** that the release hash members were shown is the one everybody was shown (no
  per-victim builds), and, with rebuilders, that independent parties got the same bytes.
- **Doesn't prove:** what any one VPS runs, or that rebuilders aren't the operator's friends.
- **Options:** Sigstore (cosign with the Rekor public log), <https://www.sigstore.dev/>
  **(unverified)**; or **a simpler co-op log**: one append-only file of signed lines
  `version, commit, sha256 of binary, sha256 of static/ tree, date`, served at
  `n3xu5.art/releases`, mirrored by two or more outside parties. A mirror that keeps old
  copies catches rewritten history.
- **Build cost:** the simple log is a day of work. Sigstore adds an OIDC identity dependency
  (a third party), so prefer the simple log first.
- **Run cost:** static files. A rebuilder is a cron job on someone else's machine.
- **Member does:** nothing. A curious member or another instance fetches and compares.

### 2.3 Browser-side checks, and why they stay weak

- **Subresource Integrity (SRI):** a `<script integrity=...>` hash pins a script **as named in the
  HTML**. The server also serves the HTML, so it can change both. It only helps against a
  third-party host, e.g. a CDN. I found no `integrity=` in `crates/web/src`. Our CSP is
  `script-src 'self'` (`crates/web/src/headers.rs`). Useless against the operator.
- **Service-worker pinning:** the first load installs a worker that checks later loads. Whoever
  serves the first load wins, and a worker can be replaced on update. Weak.
- **A browser extension that verifies served JS against a published hash:** this is the idea
  behind Meta's Code Verify, <https://github.com/facebookincubator/meta-code-verify>
  **(unverified)**. It works, but the hash list must come from a source the operator doesn't
  control, and members must install it. Requires per-browser extensions and keeping up with
  store policies. Medium build cost, low run cost.
- **Signed web bundles / Isolated Web Apps** (Chrome), <https://github.com/WICG/isolated-web-apps>
  **(unverified)**; and the proposed **WAICT** work on integrity and transparency for web apps
  **(unverified: I could not confirm its status or authors)**. If shipped broadly, these would
  fix this properly. Today they are Chromium-only or draft, and need a browser the members use
  by default.
- **Real limits:** the browser default can only be made checkable with something the member
  installs or a browser feature we don't control. Say so plainly (`PASSWORD-SPLIT.md` already
  does).
- **Native client (PLAN 4.2, D-28):** all unlock and file crypto already sits in
  `crates/client`, which compiles to native and wasm32 (`CLIENT-AND-TOOLS.md` §1). A signed,
  reproducibly built app removes "the server serves the code". That is the real fix and is
  option 2.1 applied to the client. Member does: install once from a signed release, verify
  the signature or hash once. Residual: the app still talks to the server, which sees metadata.
- **Tor Safest** runs no JavaScript at all (D-28), so only the native client is a full path there.

### 2.4 Remote attestation

- **Proves:** what code a machine booted or runs, signed by hardware, if the verifier trusts
  the vendor's root and the measurement matches a published build (needs option 2.1).
- **TPM measured boot:** a vTPM measures boot. On a VPS the hypervisor provides it, so it
  proves nothing against the host. Only a physical TPM on a machine you control helps.
- **Confidential VMs (AMD SEV-SNP, Intel TDX):** hide memory from the host, with signed
  reports. Availability on small VPS plans is **unverified and, as far as I know, rare**:
  they appear mostly on large clouds (Azure, GCP, AWS) at a price well above a $5 to $20 VPS.
  Pointers: <https://www.amd.com/en/developer/sev.html>, <https://www.intel.com/content/www/us/en/developer/tools/trust-domain-extensions/overview.html>
  **(unverified)**.
- **Doesn't prove:** anything about side channels or the vendor's honesty; and it moves trust to
  the CPU vendor and the cloud.
- **Cost:** high (monthly price, a verifier, measured images). Not "a small VPS". Recommendation:
  record as "later, if the co-op ever runs on such a host"; do not build now.

### 2.5 Instance-to-instance checks (federation)

- **A signed instance manifest** at `/.well-known/n3xu5-instance` (name suggested, not a
  standard): version, commit, binary and `static/` hashes, config policies (logging, retention,
  protection modes), canary URL and last date, signed by the instance's operator key. Peers
  fetch it, check the signature against a pinned fingerprint, compare hashes to the release log
  (2.2), and **flag or refuse** instances that don't match or whose canary is stale.
- **Build cost:** low to medium: a route, a signer script beside `scripts/canary-sign.sh`, a
  verifier reusing the canary code and `n3xu5_auth::signed`.
- **Run cost:** one small JSON file per instance, fetched on a timer.
- **Proves:** the operator **claims** a published build and a policy, and is consistent over
  time. Inconsistency is caught.
- **Doesn't prove:** that the claim is true. Without attestation (2.4) an operator can serve a
  manifest for build X and run build Y. That's the main limit. Say it.
- **Member does:** sees a label ("runs a published build, last checked …") and, optionally, pins
  an instance.

### 2.6 See less in the first place

This makes validation matter less, and is the cheapest honest gain.
- **Client-side send encryption** (REVIEW §3.2): the app or browser encrypts before the server
  sees a body, so the operator doesn't see sent mail between members. Mail to outside
  addresses can't be hidden from Resend or the recipient's server. Build: medium, C.
- **Sealed storage** (`STORAGE.md`): opaque names, a second layer, padding. Hides owners and
  recipient key ids from B2. Build: as in `STORAGE.md` §4.
- **Metadata minimisation:** logging is already low (`LOGGING.md`). Next: shielded mode padding
  (`PROTECTION-MODES.md` §2). Never zero.
- **Operator-held keys:** the less the server can be made to do with a member's key (a native
  client holding keys in the OS keychain, `CLIENT-AND-TOOLS.md` §1), the less a lying instance
  can take.

## 3. Recommended ladder

| Step | Do | Done when (artifact) | Owner | The privacy page may then say | Must NOT say |
|---|---|---|---|---|---|
| **1. Honest build record** | Pin the builder image by digest, drop the host registry mount, add path remap, build twice on two machines; publish `SHA256SUMS` and a signature at `/releases` for each deploy | Two independent builds give identical `sha256` for `n3xu5d`, `n3x`, and the `static/` tree; a signed list is live and `redeploy.sh` refuses to ship a hash not in it | C designs; O does the mechanical build changes from a brief; N signs | "Every release is built from a public commit and its hashes are published. Anyone can rebuild and compare." | "Verified", "the server runs this code", "operator-blind" |
| **2. Native app is the trusted path** | Sign native client releases with the release key; the app checks its update against the log; reproducible build for `bins/n3xu5-app` | A member can download, run `n3x verify`, and get a pass; a tampered file fails | C (crypto review), O (build) | "The native app's code doesn't come from our server and can be checked against the public log." Browser caveat stays | "Using the app makes n3xu5 operator-blind." It still sees metadata and the sent mail until step 4 |
| **3. Public log with outside mirrors** | The `/releases` file mirrored by at least two parties; a small checker that compares the mirrors | Two named mirrors hold the history; the checker flags a rewrite in a test | N picks mirrors; O writes the checker | "Release history can't be quietly rewritten without a mirror noticing." | "Nobody can ship a different build to one member" (the log doesn't see per-member served JS) |
| **4. Send less** | Client-side send encryption; sealed storage on B2 | Provider-side bytes contain no member id or PGP header (the `STORAGE.md` test); a sent-mail body never reaches the server unencrypted in a test | C | "The server doesn't see the body of mail you send to other n3xu5 members, from the app." Sealed claims as in `STORAGE.md` | "No one can read your mail". Outside recipients, Resend and Cloudflare inbound still see mail |
| **5. Instance manifest** | The signed manifest, a peer checker, a "flag or refuse" policy, then opened to other operators | Instance A rejects instance B in a test when B's build hash isn't in the log; the canary age is shown | C design, O build | "Peers check each other's published build and canary, and show a warning when they don't match." | "Instances are verified to run the published code." Without attestation that is not provable |

Attestation (2.4) is left off the ladder on purpose. Add it only if a host with real
confidential VMs appears in budget.

## 4. Questions for Nova

1. **Release key:** one new OpenPGP key for releases, or reuse the canary signer? Recommended: a
   separate key, stored with the age key plan (H4).
2. **Do you want the browser's weakness stated on the front page, not only in settings?**
   Recommended: yes, one sentence, with a link to the native app.
3. **Who mirrors the log** (step 3): friends, a second co-op, a public archive service? Each has a
   different trust story.
4. **Is Sigstore's third-party sign-in acceptable,** or do we keep to our own key and a plain
   log? Recommended: our own key.
5. **Federation policy:** should an instance that fails the check be refused, or only flagged?
   Recommended: flagged first.
6. **Will you build on a second machine** so a rebuild can be done by someone who isn't you?
   Reproducibility needs it; a friend's machine would do.

## Fact-check, 2026-11-11 (a Haiku subagent reading each page)

| Claim in the body | What the source says | Source |
|---|---|---|
| Sigstore keyless signing leans on an outside sign-in | Confirmed: Fulcio binds a short-lived key to an OIDC identity; Rekor is the public append-only log | docs.sigstore.dev |
| Meta's Code Verify checks served scripts against a published manifest | Confirmed, for Meta's own sites, as an extension for Chrome, Firefox, Edge and Safari | github.com/facebookincubator/meta-code-verify |
| Isolated Web Apps and Signed Web Bundles are Chromium-only and shipping | **Not confirmed.** The WICG repository presents it as a proposal; no shipping version was found | github.com/WICG/isolated-web-apps |
| WAICT: "could not confirm" | It exists: an early proposal for integrity and transparency of web apps, with Cloudflare and Mozilla involved, a Firefox Nightly prototype and a demo. Read from talk slides and a secondary write-up, not the draft itself. **Worth following: it is the nearest thing to a standard answer for the browser problem in §2** | waict.dev |
| `--remap-path-prefix`, `SOURCE_DATE_EPOCH` | Confirmed (rustc's command-line reference; reproducible-builds.org). Cargo's `trim-paths` and its stable version weren't confirmed | doc.rust-lang.org/rustc/command-line-arguments.html |
| Confidential VMs are rare outside the big clouds | **Too strong.** One low-cost VPS host (VPSBG, plans from about €9 a month) advertises AMD SEV-SNP, with no separate price or setup details found. Intel TDX was found only on bare metal and GPU clouds. Attestation stays off the ladder for now, but "not available at our budget" is no longer certain; it's a question to re-open with the hosting move (PLAN 2.10) | vpsbg.eu |
