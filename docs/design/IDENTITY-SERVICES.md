# Identity and cryptography as services for anyone's site (queue row 68)

*Written 2026-12-17 by C. Nova, 2026-12-11: n3xu5 will want to provide what WebCraft's new catalogue
parts need (WebCraft `docs/gaps.md` WC-36). Status: designed. The engineering below is decided here
(AGENTS.md rule 16); **what is offered, to whom, is Nova's** and is asked in §8. Nothing is built
before she answers. Status (2026-12-23): only IS-0 is built, reserving the handles mail programs
look up (#71), live since the 2026-12-23 deploy.*

Read with: `docs/SSO.md` (sign-in as it runs), `docs/design/UPSTREAM-SIGNIN.md` (D-49: n3xu5 is one
provider among many), `docs/design/KEYS.md` (members' keys), `docs/design/SHARING.md` (D-57),
WebCraft `docs/design.md` §27 (sealing) and §27.5 (the watch list, this repo's queue row 69).

## 1. What runs today

| Service | What it does | Who can use it |
|---|---|---|
| **Sign-in** (`sso.n3xu5.art`) | OpenID Connect provider: authorization code with PKCE, ID tokens (ES256), `amr` and `auth_time`, consent page for clients that aren't first-party | sites the operator registers with `n3x oidc client add` (Matrix, Gitea, the forum, WebCraft, Claude's calendar connector) |
| **Ways to prove who you are** | password (split hash), passkeys, authenticator app, email code, PGP challenge, recovery codes; and since 12-16 GitHub or any OpenID Connect provider (D-49) | members |
| **Keys** | each member's **data key**, an OpenPGP Curve25519 key made in their browser (`udk.mjs`), its secret half wrapped under a passphrase and a recovery phrase that never leave the browser (KEYS.md); crew also have their own PGP key (`users.pgp_pubkey`) for the PGP second factor | members, for their own mail and files |
| **Encrypted mail** | inbound mail is encrypted to the member's keys on arrival (`email-gate`, then `mail_bridge`); outbound mail to another domain is encrypted when that domain's WKD has a key (`mail_send.rs`) | members |
| **Sealing** (WebCraft, not n3xu5) | a form's fields sealed to an operator's OpenPGP keys before anything is written (§27) | any WebCraft `serve` operator |

What's missing for "anyone's site": a site can sign people in only if the operator registers it,
and then it learns the same `sub` every other site learns; n3xu5 **reads** WKD but doesn't
**publish** its members' keys; and a site's form can't deliver into a member's inbox.

## 2. What it is for, and what it never is

- **For** sites built with WebCraft and hosted anywhere (member sites first), co-op projects
  (Forsyth Zines, MythOS), and later outside sites the operator chooses (§8).
- **Offered beside other providers, never required (D-49).** A WebCraft part that signs people in
  lists n3xu5 as one choice among the site's providers and its own local accounts; a sealed form
  can seal to any OpenPGP key, a member's published one being one source.
- **Never a way to identify people to sites.** A site learns what the person agrees to on the
  consent page, and by default only that the same person came back (§3).

## 3. Sign-in for anyone's site

**Decided:**

1. **A different `sub` for each site, for clients that aren't first-party.** Today `sub` is the
   member's numeric id, the same at every site, so two sites can match their records. New clients
   that aren't first-party get a **pairwise** subject (OpenID Connect Core §8.1): an HMAC of the
   member id under a key derived from the instance key, keyed by the client's sector (the host of
   its redirect URIs; a client with several hosts names one with `--sector`). Reason: signing in to
   two unrelated sites mustn't let them link the person. First-party clients and every client
   registered before this keep the public `sub`, since changing it would orphan their accounts;
   `sso_clients.subject` says which (`public` or `pairwise`), set at registration and never changed
   afterwards.
2. **`openid` alone tells a site nothing but the pairwise `sub`, `auth_time` and `amr`.** `email`
   and `profile` are shown on the consent page as checkboxes, ticked only by the member, and a
   claim left unticked isn't released even if asked for. `groups` and `n3xu5_role` go only to
   first-party clients: a member's grants are the co-op's business.
3. **Registration stays the operator's** (`n3x oidc client add`). No dynamic registration (RFC
   7591) for strangers: it would make n3xu5 a free identity provider for anyone, cost the operator
   abuse work, and is the federation ladder's question (`FEDERATION-TRUST.md`), not this one's.
4. **A site that relies on n3xu5 should keep another way in.** The WebCraft parts (WC-36) and
   `SSO.md` say so: when n3xu5 is down, nobody signs in through it.

| A site gets | with `openid` | `+ email` (ticked) | `+ profile` (ticked) | first-party only |
|---|---|---|---|---|
| pairwise `sub` | yes | yes | yes | public `sub` instead |
| `auth_time`, `amr` (how they proved it, e.g. `pwd mfa otp`) | yes | yes | yes | yes |
| the mail address | | `email`, `email_verified` | | |
| the handle | | | `preferred_username`, `name` | |
| role and grants | | | | `n3xu5_role`, `groups` |

`amr` says which kind of proof was used, never which device or provider: `fed` for a provider
sign-in names no provider.

## 4. Members' public keys at their own address (WKD)

**Decided:**

1. **Off until the member turns it on**, on `/account`: "Publish my key at
   `<handle>@<email domain>`". Turning it off removes it at once (copies already fetched stay with
   whoever fetched them, and the page says so). Reason: a published key says the address exists
   and holds a mailbox, and that's the member's to say.
2. **The key published is the one their n3xu5 inbox can open**: the data key. Senders who fetch it
   encrypt before the mail leaves their machine, so neither the relay, Cloudflare nor `email-gate`
   sees it in the clear. Crew may publish their own PGP key instead (they read that mail outside
   n3xu5). The published copy carries one user ID, the address, added by the browser when the
   member turns publishing on (the data key was made with only the handle as its name); nothing
   else of the member's goes in it.
3. **Both WKD methods** (draft-koch-openpgp-webkey-service): the advanced one at
   `openpgpkey.<email domain>/.well-known/openpgpkey/<email domain>/hu/<hash>?l=<local part>`,
   which GnuPG tries first, and the direct one at `<email domain>/.well-known/openpgpkey/hu/<hash>`.
   Both are answered by n3xu5d on the co-op tenant, binary key, `policy` file present, no
   directory listing. Because `*.n3xu5.art` already resolves, the advanced host needs no DNS but
   does need Caddy to send `openpgpkey.<domain>` to n3xu5d as the co-op site rather than a member
   page: a production step for a window.
4. **`openpgpkey` is a reserved handle**, so no member can hold the advanced method's host. Today
   it isn't (checked 12-17), nor are the other names mail clients look up under a domain
   (`autoconfig`, `autodiscover`, `mta-sts`). Reserving them is a fix that doesn't wait for this
   design; a read-only count on live says whether anyone holds one.
5. **Trust is the domain's TLS**, as WKD's always is: whoever controls the server can publish
   another key. The account page shows the fingerprint, so a member can read it to someone in
   person. A key transparency log is on the watch list, not built.

## 5. A sealed form that arrives as encrypted mail

Nova's want: a site's form whose messages arrive in a member's n3xu5 inbox, encrypted, so there is
nothing on the site's server to carry off.

**Decided:**

1. **Sealed where the form is taken, as WebCraft §27 decides,** and delivered as mail:
   - **A site hosted on n3xu5** (a member site) posts to n3xu5d itself, which seals in memory to the
     member's data key and stores the result as a mail object in their inbox, the same rows
     `mail_bridge` writes. Nothing is written before it is sealed, and nothing is sent anywhere.
   - **A WebCraft `serve` anywhere else** seals with the key it fetched from the member's WKD (§4) and
     mails the sealed message to the member's address. The inbox stores it as it came.
2. **The same message as §27**: version 1 integrity-protected data, AES-256, no compression, file
   name or date; the fields in §27's indented form; padded to the next of 1 to 64 KiB; not signed.
   One way to seal (SLIM rule 5): `seal` moves to `craft-openpgp` (Sneakernet D-58) and n3xu5d uses
   that, not a second copy.
3. **A form is the member's to make:** on `/sites` they name the form, its fields and which of
   their addresses it delivers to; the site's HTML posts to `n3xu5.art/forms/<id>`. Only an owner
   makes or removes one. The form id is not a secret; what stops abuse is below.
4. **Anonymous intake gets security limits, not usage caps (D-52):** a per-IP rate as for guest
   messages (`RL_MSG`), 64 KiB, the site's doorbell budget for any notification, and the abuse
   report path. A form whose member has no data key, or has turned it off, answers 503 and says
   nothing was saved. It fails closed: never stored unsealed.
5. **What it protects against** is §27.2's table with "the site's server" for "the server": a copy
   of either disk reads nothing; **whoever controls n3xu5d (or the site's server) while a message
   arrives can read it**; whoever takes the member's passphrase can read them all.

## 6. How it fails, and what losing a key means

| What happens | Effect | What the person is told |
|---|---|---|
| n3xu5 is down | nobody signs in to a site through it; forms on n3xu5 answer 503 | the site's other ways in still work, which is why it should have them (§3.4) |
| a member loses both passphrase and recovery phrase | their data key is gone, and with it **every sealed form message and every encrypted mail ever sent to it**; nobody, the operator included, can open them | the setup screen says this today (KEYS.md §2.3); the form page says it again when a form is made |
| a member makes a new data key | WKD publishes the new one at once; messages sealed to the old one stay unreadable unless they kept the old key | the account page says so before it replaces the key |
| the server is taken over | the attacker reads what arrives while they hold it, can publish another key, and can sign people in to sites as anyone | nothing in this design hides that; fingerprints read aloud are the check |
| the OIDC signing key leaks | rotate it (`n3x oidc keygen`); sites re-read the public key from the JWKS | SSO.md |
| a site misuses what it learned | it only has what the member ticked and a `sub` no other site shares | the consent page |
| quantum computers | none of this is post-quantum; recorded messages could be opened later | flagged where keys are made and in each part, as WebCraft §27.4 does; row 69 watches for the switch |

## 7. What it costs

- **Running it:** nothing new to buy. Sign-in is a token and a row; WKD is a lookup; a sealed form
  message is a mail object in the member's own quota (D-47). The relay is used only by forms on
  other servers mailing in, which is inbound and costs n3xu5 nothing.
- **Building it:** four pieces, below. Sign-in and sealing are the strongest model's (WORKFLOW §3).
- **The operator's time:** registering each outside site, and abuse reports about forms. That is
  the real cost of offering it to sites n3xu5 doesn't know, and why §8 asks.

## 8. Questions for Nova (what is offered, to whom)

1. **Which sites may use n3xu5 sign-in:** members' own sites and co-op projects only (recommended
   to start), or any site whose operator asks?
2. **Sealed forms into the inbox:** for every member, or only those who may publish pages (the same
   gate as member sites)?
3. **WKD:** offered to every member (recommended: it is off until each turns it on), or crew only?

## 9. Work, in order (briefs after Nova's answers)

| # | What | Who |
|---|---|---|
| IS-0 | Reserve `openpgpkey`, `autoconfig`, `autodiscover`, `mta-sts` as handles (no wait). **Done 12-17, #71** | C |
| IS-1 | Pairwise `sub` and ticked claims: migration (`sso_clients.subject`), `--sector`, the consent page | C |
| IS-2 | WKD: the account switch, the user ID added in the browser, both methods served, the Caddy step | C (browser key code), S (routes), N (Caddy) |
| IS-3 | Sealed forms into the inbox, on `craft-openpgp`'s `seal` once it's there | C |
| IS-4 | WebCraft parts that use them (WC-36): sign in with n3xu5 beside the others, a form sealed to a member's published key | WebCraft, C briefs |
