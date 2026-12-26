# Security

n3xu5d runs the co-op's sign-in, mail, files and pages. If you find a way to break any of that,
please tell us privately first, so it can be fixed before anyone else can use it.

## How to report

- **GitHub's private vulnerability reporting:**
  [Report a vulnerability](https://github.com/n3xu5-art/n3xu5-rs/security/advisories/new).
  Only the maintainers see the report.
- **Mail:** security@n3xu5.art. Encrypt to the key the co-op publishes at its WKD if you can.

Please don't open a public issue or pull request for it. Say what you found, how to reproduce it,
and what it lets someone do. You'll hear back within a week, and we'll agree on when it's made
public, usually once a fix is released.

The same contact is served as [`/.well-known/security.txt`](https://n3xu5.art/.well-known/security.txt)
(RFC 9116).

## What's in scope

- `n3xu5d` and `n3x`: sign-in (passwords, passkeys, codes, OpenID Connect), sessions, accounts,
  mail, files, member pages, groups and the admin pages.
- The mail ingest Worker in `workers/email-gate/`.
- The infrastructure the co-op depends on, including its domain registration and DNS, when the
  problem is ours to fix.

## What isn't

- Problems in a member's own page that come from what they chose to put on it.
- Denial of service by sheer volume.
- Reports that only list missing headers or scanner output with no way to use them.

## Incidents

When something happens to the co-op's systems, even an attempt that failed, it's written up in
[`docs/incidents/`](docs/incidents/README.md), so members can see what happened and what changed.

Thank you for looking.
