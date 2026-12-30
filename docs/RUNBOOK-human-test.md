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
   **Expect:** everyday, make and community sections, and you can find mail, Drive, documents, the
   forum and games without knowing their addresses.
2. Visit **settings** (the quiet row under the apps): week start, clock, links to second factors and recovery.
   Change week start to Monday and save. **Expect:** "saved."
3. **Calendar** (`/cal`): **expect** the month grid starting on Monday.
4. **Chat** (`/chat`): **expect** IRC and Matrix details, with a link to Element.
5. Optional: add a second factor at **sign-in and security** (an authenticator app or a passkey),
   sign out, sign back in with it.

## 4. Encryption, with nothing to set up (5 min)

1. Open **mail** for the first time.
   - **Expect:** no setup step and no question. A short "getting ready", then your inbox.
   - **Expect:** an offer to enter your password once, which you can ignore and keep working.
2. Sign out and back in. **Expect:** nothing asks you anything.
3. Enter your password in the offer. Try a wrong one first: **expect** a clear refusal. **Expect:** the
   right one makes the offer go away.
4. Open n3xu5 in a different browser app, one you haven't used for this test (Chromium if you've been
   in Firefox). A second window of the same browser, even a private one, shares your sign-in and
   doesn't count. Sign in. **Expect:** it asks for your password once, then never again there.
5. **Note:** was it clear why it asks for your password here, after you've just signed in?

## 5. Drive, Apps and sharing (20 min)

You'll need a second person or a second account for steps 7 to 10, ideally on another device.

1. **Drive** (`/drive`). **Expect:** My Drive, Shared with me, Trash and storage used, with no prompt.
2. **+ New → New folder**, name it, open it. **Expect:** breadcrumbs above the list.
3. Drop a small text file and a `.docx` into the page, then use **+ New → Upload folder** on a folder
   with something in it. **Expect:** real names, and the folder's structure kept.
4. **+ New → Document**. **Expect:** WordCraft, on its own start screen. Pick Blank document, type a
   line and **Save**. Close it. **Expect:** the file is in this folder. Open it again: your line is there.
   Repeat with **+ New → Spreadsheet**. From the home page, the **documents** tile should do the same.
5. On a row's **⋯**: rename, **Move to…**, then **Move to Trash**. Open **Trash**: **Restore** one, delete
   one forever, and check a folder restores with what was in it.
6. Search for a file by name from another folder. **Expect:** it's found.
7. **⋯ → Share** on a folder, and type the other account's name. **Expect:** it moves to **Shared with
   me**, the original goes to Trash, and the message says so. Try a name that doesn't exist first:
   **expect** a clear message and nothing changed.
8. As the other account: **Shared with me** shows it, the file opens in its app, and a saved change
   is there when the first account reloads.
9. Open the same document on both sides and save on both. **Expect:** the second gets "Someone saved
   a newer version" with **Keep a copy**. Nobody's work is lost.
10. **People → Remove** the other account while they have a document open, then have them save.
    **Expect:** they lose access with a clear message. Back as the owner, older files still open.
11. **Apps** (`/apps`). Open every app once, on a machine with a real graphics card. **Note** any that
    stay black or fail, especially FigCraft, FilmCraft, DesignCraft, PhotoCraft, SoundCraft,
    MaterialCraft and TextureCraft, which nobody has watched draw yet. `.pptx` files download from Drive
    for now, because DeckCraft's released build can't open them from there.

## 5a. Forum, boards and games (10 min)

1. **Forum** from the top bar. **Sign in with n3xu5**, and choose a forum name. **Expect:** no second
   password. Post in General and reply. Everything should work with JavaScript off.
2. **Private boards** (`/boards`): create one, add the other account, post a topic, reply as them.
   **Expect:** only members can see it. Old `/spaces` links land here or in Drive.
3. **Games** (`/games`), signed out: play a few moves of **checkers** against the computer, and try two
   players on one device. Bookmark a game and come back to it. Open Five Dollar Wrench.
4. **Credits** (`/credits`): **note** anyone missing.

## 6. Mail (3 min)

1. **Mail** (`/mail`). **Expect:** an empty inbox and **no** request for a private key anywhere.
   (New members' addresses don't receive outside mail yet; the homepage says "soon".)
2. **Note** whether that's clear from the page itself.

## 7. Recovery (5 min)

1. In a browser that has never signed in, sign in. **Expect:** Drive asks for your **password**, once.
   Type a wrong one: **expect** a clear refusal. Type the right one: **expect** your files.
2. Reload. **Expect:** no second prompt.
3. At `/mail/keys`, save a recovery phrase, then **stop using my password for this**. In a fresh browser,
   **expect** your password refused and the recovery phrase to work.

## 8. Report a problem (2 min)

1. `/report`. **Expect:** "choose one" selected, nothing urgent pre-chosen, and the warning never
   to attach abusive images.
2. Send a report with kind **spam** and where `testrun, please ignore`. **Expect:** "report sent"
   and a private link. (Don't pick child abuse, an intimate image or trafficking: those page you through ntfy.)
3. As admin later, check the ticket arrived in the support queue.

## 9. Phone and Tor (5 min)

1. Repeat steps 1, 5.1–5.4 and 5a.3 on a phone. **Note** anything cramped, cut off or hard to tap.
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
