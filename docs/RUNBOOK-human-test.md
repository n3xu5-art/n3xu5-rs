# Runbook: the first human test, as a brand-new member

**Who:** Nova (or anyone not on the crew), before launch. **Time:** about 45 minutes.
**Where:** the beta space, `beta.n3xu5.art`, signing in at `sso.n3xu5.art` (the platform itself launches at `n3xu5.art` with the cutover). This makes a real account and
deletes it at the end.

**Why:** everything below has been tested by code and checked by an agent, but no person has
ever walked through it start to finish. Every place you hesitate, get confused or see something
odd is a finding, even if it "works". From the old QA runbook: *every question you ask is a
documentation bug.*

## Before you start

- [ ] A **fresh private window** (no saved n3xu5 cookies). Desktop first; a phone pass is step 9.
- [ ] A password manager open, for the passphrase and recovery phrase you'll be given.
- [ ] Somewhere to note findings: for each one, the step number, what you expected, what
      happened, and a screenshot if it's visual.
- [ ] Pick a throwaway handle, e.g. `testrun-1104`. Don't reuse it later: deleted handles are
      retired for good.

## 1. Arrive (5 min)

1. Open `https://beta.n3xu5.art/`.
   - **Expect:** the short homepage: services, the "play" section, "Anyone can make an
     account", footer links to terms, privacy, report a problem.
2. Read `/terms` and `/privacy` as a stranger would. **Note** anything unclear, or anything
   that sounds like a promise we might not keep.
3. Open `/canary`. **Expect:** "Current", signed 2026-11-04, your key's fingerprint.
4. Click **play → Five Dollar Wrench**. **Expect:** it loads without an account.

## 2. Join (5 min)

1. From the homepage, **join**. **Expect:** you land on `sso.n3xu5.art/join` with "Make an
   account. An invite is only needed for crew." and links to the terms and privacy.
2. Leave the invite empty; enter your handle and a 12+ character password; leave the PGP key
   empty. **Create account.**
   - **Expect:** "Welcome, <handle>. You're in as user." and a sign-in link.
3. Try joining again with the **same handle**: **expect** "handle taken". Try `admin`:
   **expect** "that handle is reserved".

## 3. Sign in and look around (5 min)

1. Sign in. **Expect:** the sign-in page at `sso.n3xu5.art`, then the hub on `beta`.
2. Visit **settings** (the hub tile): week start, clock, links to second factors and recovery.
   Change week start to Monday and save. **Expect:** "saved."
3. **Calendar** (`/cal`): **expect** the month grid starting on Monday.
4. **Chat** (`/chat`): **expect** IRC and Matrix details, with a link to Element.
5. Optional: add a second factor at **sign-in and security** (an authenticator app or a passkey),
   sign out, sign back in with it.

## 4. Encryption, with nothing to set up (5 min)

1. Open **mail** for the first time.
   - **Expect:** no setup step and no question. A short "getting ready", then your inbox.
   - **Expect:** an offer to save a recovery phrase, which you can ignore and keep working.
2. Sign out and back in. **Expect:** nothing asks you anything.
3. Save the recovery phrase from the offer. **Expect:** twelve words, then the offer goes away.
4. Open n3xu5 in a different browser. **Expect:** it asks for the recovery phrase once, then never
   again there.
5. **Note:** was it clear what the phrase is for, and what happens without it?

## 5. Files and the office apps (10 min)

1. **Files** (`/files`). **Expect:** "unlocked. lock now" with **no prompt** (you unlocked during
   setup), and "0 KB of … used".
2. Upload a small text file and a `.docx` (any Word file). **Expect:** both listed with their
   real names.
3. Open the `.docx` with the editor. **Expect:** WordCraft opens in the page, with your document.
   - Type a line, **save**. Close the editor. **Download** the file: **expect** your new line in
     it (open it in LibreOffice or Word).
4. If you have a spreadsheet (`.xlsx`) or a PDF, try GridCraft and PdfCraft the same way.
   **Note** anything that doesn't start, looks wrong, or doesn't save. (These apps are new on the
   server and nobody has watched them start in a browser yet.)
5. Delete the text file. **Expect:** it moves to **trash**, shown with its name and "counts
   toward your quota". **Restore** it; delete it again; **empty trash**.
6. **Lock now**, then reload the page. **Expect:** the passphrase prompt. Type a **wrong**
   passphrase: **expect** "wrong passphrase". Type the right one: **expect** your files back.

## 6. Mail (3 min)

1. **Mail** (`/mail`). **Expect:** an empty inbox and **no** request for a private key anywhere.
   (New members' addresses don't receive outside mail yet; the homepage says "soon".)
2. **Note** whether that's clear from the page itself.

## 7. Recovery (5 min)

1. Go to `/mail/keys` → **forgot your passphrase?** Enter your **recovery phrase**.
   - **Expect:** a new passphrase is shown; save it.
2. Lock, reload `/files`, and unlock with the **new** passphrase: **expect** your files.
3. Try the **old** passphrase: **expect** "wrong passphrase".

## 8. Report a problem (2 min)

1. `/report`. **Expect:** "choose one" selected, nothing urgent pre-chosen, and the warning never
   to attach abusive images.
2. Send a report with kind **spam** and where `testrun, please ignore`. **Expect:** "report sent"
   and a private link. (Don't pick child abuse or trafficking: those page you through ntfy.)
3. As admin later, check the ticket arrived in the support queue.

## 9. Phone and Tor (5 min)

1. Repeat steps 1 and 5.1–5.2 on a phone. **Note** anything cramped, cut off or hard to tap.
2. Optional: open the homepage, `/terms` and the sign-in page in **Tor Browser at Safest**.
   **Expect:** they work without JavaScript; encryption features say they need it (D-28).

## 10. Leave (3 min)

1. **Account** → **delete your account**. Type a wrong handle first: **expect** "type your handle
   exactly"; nothing deleted.
2. If it asks you to sign in again first, do (it needs a sign-in within 10 minutes).
3. Type the handle exactly → **delete my account forever**. **Expect:** "account deleted".
4. Try signing in again: **expect** it fails. Try joining with the same handle: **expect** "that
   handle is reserved".

## After

Send the findings list back (or paste it into a new conversation). For each finding:
`step · expected · happened · screenshot?`. The agent turns each into a fix, a doc change, or a
plan row, and says which.
