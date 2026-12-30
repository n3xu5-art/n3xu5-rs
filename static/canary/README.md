# The canary archive

These are the signed canaries of n3xu5, exactly as they were signed. `/canary/archive` shows them, and shows which words changed
between two of them.

| File | What it is |
| --- | --- |
| `<time>.asc` | A signed canary. The name is the time of the signature, in UTC. |
| `<date>.lost` | We signed a canary on this day, but we do not have the signed file. If you have it, please tell us. |
| `keys/<fingerprint>.asc` | A public key that signed a canary. An old key stays here, so that old signatures can be checked. |

Rules:

- Do not change or delete a signed canary or a key. The `canary-archive` workflow refuses a pull request that does this.
- Do not add a canary by hand. Each day, the workflow gets the canary from the site and adds it if it is new. It adds a file only if
  a key in `keys/` signed it. The server cannot add a different text here, because it does not have the private key.
- A new signing key comes in a pull request of its own, before the first canary that it signs.
- Never put a private key here.

Check a canary yourself:

```sh
gpg --import static/canary/keys/*.asc
gpg --verify static/canary/2026-12-30T184654Z.asc
```
