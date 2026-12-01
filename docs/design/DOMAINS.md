# Domains and DNS: the co-op's own, and projects' (design, D-26, 2026-10-30)

**Status:** design for review, not built. It extends D-4 (registrar) and D-5 (DNS), and fits
the protection modes (D-25).

**Nova, 2026-10-30:** move to a registrar that doesn't require ID "eventually", and work out
how projects **hosted on a shared instance** (not on their own) get domains and DNS.

## 1. Registrars

**The constraint:** registrars accredited by ICANN (almost every `.com`, `.net`, `.art` and the
like) must collect and verify a registrant's contact details. So "no KYC" there means a
**privacy service that registers the domain in its own name** and contracts with you. That's
Njalla's model.

| Option | Your identity shows | Who legally holds the domain | Fits |
|---|---|---|---|
| Porkbun (today) | to the registrar; public WHOIS is redacted | you | Public mode; `n3xu5.art` itself |
| Njalla-style proxy | to nobody (crypto payment possible) | the proxy, by contract with you | Private and Shielded personas and projects |
| A country-code domain with looser rules | depends on its registry | you | to survey before choosing one |
| No registrar: onion (later I2P) | nobody | the key holder | Shielded mode, always alongside |

**Recommendation (D-4 unchanged in substance):**
- Persona and shielded-leaning domains move to a proxy registrar first.
- `n3xu5.art`, the name the co-op stands on, stays with a named registrant (Public mode),
  where losing it to a proxy's dispute is the bigger risk.
- Every shielded space also gets an onion address, so it never depends on a registrar.
- Before moving anything: write down each candidate's terms on suspension, disputes and
  transfer-out, then do one cheap test domain first.

## 2. Domains for hosted projects: four tiers

A project hosted on the co-op's instance picks one of these. Which ones it may pick follows its
protection mode (§3).

### Tier 1: a free subdomain, `<project>.<projects domain>`

- **A separate registered domain for projects**, not `n3xu5.art` itself. That keeps project
  cookies and pages apart from the co-op site's trust (the open "separate domain for member
  pages" item; member pages should move to the same one).
- **One wildcard certificate** (DNS-01 challenge), so individual project names never appear in
  Certificate Transparency logs.
- n3xu5d answers for any label under it that maps to a project. No DNS change per project.
- Free and instant. It's the default.

### Tier 2: bring your own domain (the main path)

The project keeps owning its domain at any registrar. That's the exit path: it can point the
domain elsewhere at any time.

1. In the project's settings, an admin enters the domain. n3xu5d shows:
   - a **TXT record** to prove ownership (`_n3xu5-verify.<domain>` = a random token);
   - the **A/AAAA or CNAME** to point at us;
   - optionally **MX, SPF, DKIM and DMARC** (DMARC is RFC 9989, which replaced RFC 7489 in May 2026) for mail on that domain (with Stalwart, RS-42).
2. n3xu5d checks the TXT record and marks the domain verified.
3. **Certificates on demand:** Caddy's `on_demand_tls` calls an `ask` URL on n3xu5d
   (`GET /internal/tls-ask?domain=…`, reachable only from Caddy) that says yes **only for
   verified domains**. Without that check, anyone could point names at us and make us request
   certificates for them, which can exhaust our rate limits.
4. If the TXT record disappears, the domain is unverified after a grace period and stops
   getting certificate renewals.

### Tier 3: managed DNS (project admins edit their records in n3xu5)

For projects that want us to run their DNS.
- **Short term:** delegated subzones on the projects domain, with records written through the
  Cloudflare API by n3xu5d with a **token scoped to that zone only**. Members never see the
  token. Record types are limited (A, AAAA, CNAME, TXT, MX, CAA), and names are limited to the
  project's own subtree.
- **Long term:** our own authoritative DNS (the hickory-dns line in D-5) running on two boxes,
  with each project's zone delegated to it. That's also the step that removes Cloudflare from
  DNS. Zones are exportable as standard zone files.

### Tier 4: the co-op registers a domain for a project

Through registrar reseller APIs (Porkbun and Njalla both have APIs). Last, because it makes the
co-op a custodian.
- **Public projects:** registered in the project's own name, so they own it outright.
- **Private and shielded projects:** through the proxy registrar.
- **Guaranteed transfer-out**, written into the co-op charter: on request the co-op hands over
  the transfer code within a fixed time, whatever the dispute, unless a court orders otherwise.
- **Cost:** passed through at cost, paid by the project.

## 3. By protection mode

| Mode | Tier 1 | Tier 2 | Tier 3 | Tier 4 |
|---|---|---|---|---|
| Public | yes | yes | yes | in the project's own name |
| Private | yes | yes | yes | via the proxy registrar |
| Shielded | **no subdomain page by default** (a name ties spaces together); the onion address instead | yes, if they bring a proxy-registered domain | no | via the proxy registrar |

## 4. Order of work

1. Choose and register the **projects domain**; issue the wildcard certificate; move member
   pages to it. This needs Nova: buying a domain, a DNS change.
2. **Tier 2**: the verification records, the `tls-ask` route, the project settings page.
3. **Tier 3, short term**, on the scoped Cloudflare token.
4. The registrar survey (§1), then the move of persona domains.
5. Our own authoritative DNS (D-5), then Tier 4.

## 5. Questions for Nova

1. The projects domain: a name you'd like, or should I list available candidates?
2. Should member pages move to it as well? (Recommended: yes, same reasons.)
3. Is there a budget line for registering domains for projects (Tier 4), or is that strictly
   pass-through?
