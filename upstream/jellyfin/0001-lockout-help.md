# 0001: the lockout help promises administrators five tries  (project: jellyfin/jellyfin-web, shape: issue or a one-line PR)

**State:** noticed. Facts only: Nova writes the post (see README.md here).
**Noticed:** 2026-12-24, while checking how a Jellyfin on a media link locks accounts.

## What happens
- Dashboard, Users, an account, "Failed login tries before user is locked out". The help says that zero
  means "the default of three tries for normal users and five for administrators".
- Set it to 0 for an administrator and save: it reads back as **3**. Same for an ordinary account.

## How to see it
Jellyfin 12.4.0, a fresh container. An ordinary account set to 0 was locked at the third wrong password. An
administrator set to 0 read back as 3.

## Where
- The words: `OptionLoginAttemptsBeforeLockoutHelp` in jellyfin-web `src/strings/en-us.json`.
- The number: `UserManager.UpdatePolicyAsync` in jellyfin, `0 => 3`, with no look at whether the account is
  an administrator.

## What would fix it
Either the words say three for everyone, or the server gives administrators five. Theirs to choose, so an
issue fits better than a pull request.

## Looked for it already
No issue or pull request about it in the jellyfin organisation (searched 2026-12-24: "before lockout", "five for
administrators", `LoginAttemptsBeforeLockout`).

## Log
