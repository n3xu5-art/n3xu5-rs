# The canary archive

These are the signed canaries of n3xu5, exactly as they were signed. `/canary/archive` shows them, and shows which words changed
between two of them.

| File | What it is |
| --- | --- |
| `<time>.asc` | A signed canary. The name is the time of the signature, in UTC. |
| `<date>.lost` | We signed a canary on this day, but we do not have the signed file. If you have it, please tell us. |
| `notes/<date>.asc` | A signed note about a gap between two canaries. `notes/<date>.txt` is its text, before the signature. |
| `keys/<fingerprint>.asc` | A public key that signed a canary. An old key stays here, so that old signatures can be checked. |

Rules:

- Do not change or delete a signed canary, and do not delete a key. The `canary-archive` workflow refuses a pull request that does
  this. A key file can change if it is the same key, with a new last day or a revocation.
- A `.lost` line goes only when the signed file of that day comes in its place.
- Do not add a canary by hand. Each day, the workflow gets the canary from the site. If it is new and a key in `keys/` signed it, the
  workflow adds it to the branch `canaries`. Our server cannot add a different text, because it does not have the private key.
- If the workflow gives a warning about a new file, open a pull request from `canaries` to `main`. Do this before the next deploy,
  because the site shows the files of `main`.
- A note is not a canary. The page shows it at a gap only if its signature is good and its text names the three days: the canary
  before the gap, the day that the next one was due, and the day that it came. The gap stays. `scripts/canary-note.sh` signs one.
- A new signing key comes in a pull request of its own, before the first canary that it signs.
- Never put a private key here.

Check a canary yourself:

```sh
gpg --import static/canary/keys/*.asc
gpg --verify static/canary/2026-12-30T184654Z.asc
```
