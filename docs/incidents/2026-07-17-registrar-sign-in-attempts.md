# Failed sign-ins to the registrar account (2026-07-17 to 2026-12-23)

## Status

Closed. Nobody got in.

## Summary

The co-op's domains are registered at Porkbun under the operator's account. Between July and
December 2026, Porkbun reported three failed sign-ins to that account from three different
addresses. The spread over five months suggests automated password guessing against a known
account rather than one person, though we can't be sure.

## Timeline (UTC)

| When | What | Source |
|---|---|---|
| 2026-07-17 | Failed sign-in using the account's email address, from an IPv6 address | Porkbun's alert email |
| 2026-07-17 | Failed sign-in using the account's email address, from an IPv4 address | Porkbun's alert email |
| 2026-12-23 04:14 | Failed sign-in using the account's user name, from a home internet connection in the US (Optimum) | Porkbun's alert email |
| 2026-12-23 06:30 | Audit of n3xu5-box's logs for the December address | the operator's laptop |

The July alerts don't show a time of day.

## What we checked

- n3xu5-box: no sign of entry, and the December address doesn't appear in its logs.
- Not checked yet: whether the two July addresses appear in n3xu5-box's logs, and Porkbun's own
  login history for the account.

## What changed

Done:

- The co-op publishes a security contact in [`SECURITY.md`](../../SECURITY.md) and keeps this
  log. `/.well-known/security.txt` serves the same contact once it's deployed and set.

Still to do, by the operator:

- Turn on a security key as the registrar account's second factor.
- Turn on two-factor sign-in for the Gitea server, and harden its SSH port (2222), which stays
  open so others can use the co-op's Gitea too.

## What we didn't do and why

We didn't report the addresses to their networks or to law enforcement. Nothing was lost and
nobody got in, and the December address is a home connection that is probably someone's
compromised device.
