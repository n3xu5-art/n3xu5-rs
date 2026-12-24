# Protection modes: from shielded to fully public, on one platform (design, 2026-10-30)

**Status:** direction from Nova (D-25), design by C, **not built**. For Nova's review.

**Nova's words:** *"alternate between darknet level protections and perfectly compliant
taxpaying on a situational basis. The freedom of tutanota or proton or dread or darkforest or
i2p but with the option to also run something totally public and compliant through the same
platform… one big shared modular space… We don't attack authoritarian creep by attacking, we
defend and comply so well it's impossible to justify not using us."*

## 1. The idea

One account, one platform, and **each space chooses how exposed it is**. A space is anything
with its own settings: an instance, a project, a persona, a member page, a mailbox. Choosing a
mode changes defaults and limits for that space only. Nothing about one space's mode leaks into
another's.

This is mostly **presets over machinery we already have or have designed**: security policies
where the strictest rule wins (D-22), recovery choices (RS recovery), siloed personas (Vault
`governance/siloed-personas.md`), and the operator-blind storage.

## 2. The three modes

| Setting | **Public** (named, compliant) | **Private** (the default) | **Shielded** (darknet-level) |
|---|---|---|---|
| Who you are | a real name or organisation, shown | a handle; no real name needed | a persona unlinkable to your other personas; no email or phone ever asked |
| How people reach it | the clear web, indexed by search engines | the clear web, `noindex` by default | **also** an onion service, and I2P later (D-12); works in Tor Browser at Safest, no JavaScript needed |
| Data | encrypted at rest; public pages public on purpose | end-to-end encrypted, operator-blind | the same, plus **padding** of sizes and times where we can, and no plaintext metadata we can avoid |
| Logs | kept as the law where it operates requires, published retention | minimal: errors only, short retention | none tied to the space beyond what keeps the service running; no IPs |
| Mail to the outside world | yes, with DKIM, under the space's name | yes | **off by default**: outside mail reveals metadata to other servers. Mail inside n3xu5 only |
| Sign-in and recovery | any second factor; recovery as the member chooses | the member's choice (RS recovery) | passkeys or PGP; **no email recovery** (it links an identity); recovery codes kept offline |
| Payments (later) | ordinary invoices, receipts, tax records | ordinary or anonymous-friendly options | anonymous-friendly options only, and nothing that ties back to another persona |
| Legal requests | answered through a published process; transparency report | the same process, and we can only hand over what we can read (ciphertext and minimal metadata) | the same, and by design there's almost nothing readable to hand over |
| Public record | tax filings, co-op books, named officers | — | — |

**Every mode is compliant.** Shielded mode doesn't hide from the law; it holds very little that
anyone could read. Answering a lawful request truthfully with "here is the ciphertext; we hold
no key" is compliance. That's the "defend and comply so well" posture: the platform is
defensible because every mode follows the rules, and the strongest privacy comes from design,
not from refusing.

## 3. Rules that hold in every mode

1. **The hard exclusions apply everywhere** (Vault `governance/ethics-charter.md` §2), per
   persona, whatever the mode.
2. **Darknet-level *protections*, not darknet *markets*.** Ethics charter §3 stands: n3xu5 runs
   onion and I2P access and privacy infrastructure; it doesn't host or mirror darknet markets or
   forums. "The freedom of Dread" here means its protections (onion-only reach, no JavaScript,
   no identity required), not its content.
3. **Modes never weaken each other.** A member with a public persona and a shielded one gets two
   silos: separate keys, sessions, storage and handles. A public space can't link to or name a
   shielded one, and nothing the platform shows connects them.
4. **Moving to a stricter mode is always allowed; moving to a looser one asks first**, with a
   plain warning about what becomes visible (and that what was already public stays public).
5. **Projects can require a mode**, as they can require second factors (D-22): a project can
   say "shielded only", and members join it with a persona that meets it.
6. **Honest labels.** Each space shows its mode and what it does and doesn't protect, in plain
   words, wherever members act in it.

## 4. Where it lands in the code (sketch)

- **`crate::modes`**: the three presets as values for policy fields that already exist or are
  planned (`security_policies`, recovery choices, page CSP, log level, `noindex`, outbound
  mail), applied with the strictest-wins rule.
- **A `mode` column** on spaces that have settings (projects and personas first), defaulting to
  `private`.
- **The onion service** as its own small Caddy in front of the same n3xu5d, so the live one isn't
  touched (`docs/RUNBOOK-onion.md`; public pages first). Shielded spaces
  answer there; their clear-web addresses can be turned off.
- **Logging**: a per-request flag from the space's mode, so shielded requests skip access
  logging entirely.

## 4a. The onion service's key (after Dread, October 2026)

Dread lost its onion keys two ways: a bug in GoBalance (a Go onion load balancer that signed
with half of Tor's expanded key, reportedly letting anyone compute the secret key), and an
operator uploading the key inside an update. Then impostors used the address. So:

- **No onion load balancer.** One `tor` daemon with a plain `HiddenServiceDir`; if balancing is
  ever needed, only an audited one, never GoBalance.
- **The key never travels.** Generated on Nova's machine (a vanity `n3xu5…` prefix takes seconds
  with `mkp224o`), copied to the VPS once over SSH, owner-only inside Tor's directory. Never in a
  repo, image, deploy or update; carried only inside the age-encrypted backup; a guard refuses
  commits containing a Tor key file.
- **Limit:** C Tor keeps an onion service's master key on the server, so a seized or
  compromised box means a compromised address.
- **Rotation by signature.** The address is published signed with the canary key and served
  from `n3xu5.art` (`Onion-Location`); a move is a signed announcement, so a leaked key can't
  pass as us.

## 5. Honest limits

- **Browser-served code** (00-RESTACK, north star): whoever runs the server can ship bad
  JavaScript. Shielded mode works without JS, and native clients with signed builds are the
  real answer.
- **One box has one operator.** Padding and minimal logs reduce what's collected; they don't
  make the operator anonymous to themselves, or protect against a seized, running box.
- **Correlation by the member**, for example using two personas from the same browser at the
  same moment, isn't something the platform can prevent. We can warn about it.
- **Member pages on subdomains** (`handle.n3xu5.art`) put each name in Certificate
  Transparency logs, unless the certificate is a wildcard. The siloed-personas design chose
  `n3xu5.art/@handle` for this reason. Shielded personas shouldn't get a subdomain page;
  check which certificate Caddy issues for member pages before shielded mode ships.
- **This isn't legal advice.** Public mode's duties (tax, records, lawful requests) depend on
  where the co-op is registered (the alpha charter, open question 1).

## 6. Questions for Nova

1. Is **three modes** right, or do you want a finer dial (each setting chosen separately, with
   the modes as starting points)? Recommended: three presets, with any setting adjustable
   within what's stricter.
2. Should **shielded mode turn on the onion service now** (D-12 said "at launch, not now")?
3. Payments: which anonymous-friendly options you'd consider. That's its own decision, later.
