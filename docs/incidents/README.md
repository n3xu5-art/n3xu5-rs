# Incident log

Every security incident on n3xu5's systems gets a file here, including attempts that failed. It's
a public record so members can judge for themselves how the co-op is run. Like the rest of the
documentation it's CC0.

## What counts

Anything that tried to, or did, reach the co-op's systems or the accounts that control them
without permission: sign-in attempts against the operator's accounts (registrar, DNS, hosting,
code hosting), break-ins, leaks, lost keys, and outages caused by an attack. A routine scan that
our limits turned away doesn't need a file.

## One file per incident

Name it `YYYY-MM-DD-short-name.md` after the day it started (UTC). Use these headings, and write
"none" or "not known" rather than leave one out:

1. **Status:** open or closed, and whether anyone got in.
2. **Summary:** two or three sentences anyone can follow.
3. **Timeline (UTC):** what happened and when, with the source of each line.
4. **What we checked:** where we looked and what we found, including what we haven't checked.
5. **What changed:** fixes made, and fixes still to make with who makes them.
6. **What we didn't do and why:** reports not filed, steps skipped.

## What stays out

- Account user names, email addresses and passwords, ours or anyone's. They help the next try.
- Full IP addresses of home connections. They're often someone's hijacked router, so we name the
  network and country instead. Addresses of known hosting or proxy networks may be listed.
- Anything that would help repeat an attack before it's fixed.
- Members' identities, unless a member agrees.

## Incidents

| Started (UTC) | What | Status |
|---|---|---|
| 2026-07-17 | [Failed sign-ins to the registrar account](2026-07-17-registrar-sign-in-attempts.md) | closed, nobody got in |
