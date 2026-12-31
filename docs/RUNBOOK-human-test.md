# The human test: walk through n3xu5 as a new member

Code tests each part below. This page is for a person: go through the site from start to finish, one time, as a new member.
You make a real account, and you delete it at the end.

- **Who:** Nova, or a person who did not build the site.
- **Time:** about one hour and a half with all parts. Part 5, and step 2 of part 6, need a second person or a second account.
- **Where:** `https://n3xu5.art`. You sign in at `sso.n3xu5.art`.

Each place where you stop, do not understand, or see something strange is a result, also if it "works". Each question that you
have is a fault in our words.

The names of the buttons here are from `main` on 2026-12-31. If the live site is older, some names are different.

## Before you start

- [ ] Make a **new profile** in a desktop browser. It has no cookies of n3xu5. Do not use a private window: many of them cannot
      keep the keys, and then part 4 is different.
- [ ] Open a password manager, for the password and the recovery phrase.
- [ ] Have a place for notes. For each result, write the number of the step, what you expected, and what occurred. Add a picture
      if you can see the fault.
- [ ] Choose a handle that you do not want to keep, for example `testrun-0106`. After you delete the account, nobody can use that
      handle again.

## 1. Arrive

1. Open `https://n3xu5.art/`. **Expect:** a short page with "what's here", "play" and "join", and links at the bottom to the terms,
   the privacy page and the two report pages.
2. Read `/terms` and `/privacy` as a stranger. **Write down** what is not clear, and each promise that we possibly cannot keep.
3. Open `/canary`. **Expect:** "Current", the day of the signature, the day when the next one is due, and the fingerprint of the key.
4. Below "play", open **Five Dollar Wrench**. **Expect:** it starts with no account.

## 2. Join

1. On the front page, press **join**. **Expect:** the page `sso.n3xu5.art/join`. It says that only crew need an invite, and it has
   links to the terms and the privacy page.
2. Let the invite and the PGP key stay empty. Type your handle and a password of 12 characters or more. Press **create account**.
   **Expect:** "Welcome, <handle>. You're in as user." and a link to sign in.
3. Join again with the **same handle**. **Expect:** "handle taken".
4. Join with the handle `admin`. **Expect:** "that handle is reserved".

## 3. Sign in and look around

1. Open `https://n3xu5.art`, and press **sign in**. **Expect:** the sign-in page of `sso.n3xu5.art`, then your home page on `n3xu5.art`. It has three groups: "everyday",
   "make" and "community". You can find mail, drive, documents and games with no address.
2. Open **settings**. Change "week starts on" to Monday, and press **save**. **Expect:** "saved."
3. Open **calendar** (`/cal`). **Expect:** a month that starts on Monday.
4. Open **chat** (`/chat`). **Expect:** how to use IRC and Matrix, and a link to Element.
5. Optional: in settings, open **second factors**, and add an authenticator app or a passkey.
   To try it, press **sign out**, then **Sign out there too**, and sign out on that page. Sign in with your password and the new factor.

## 4. Encryption, with nothing to set up

1. Open **mail** for the first time. **Expect:** no question and no choice. "Getting your encryption ready..." shows for a short
   time, then your inbox. A box asks for your password one time. You can ignore it and continue.
2. Sign out, and sign in again. **Expect:** mail and drive open, and nothing stops you. The box is still there.
3. In the box, type a wrong password, and press **use my password**. **Expect:** a clear refusal. Type the correct one. **Expect:** the
   box goes away.
4. Open n3xu5 in a **different browser**, for example Chromium if you use Firefox. A second window of the same browser is not
   sufficient. Sign in, and open mail. **Expect:** "This device doesn't have your encryption keys yet." and a field for your password.
5. Type a wrong password. **Expect:** a clear refusal. Type the correct one. **Expect:** your inbox.
6. Load the page again. **Expect:** no second question.
7. **Write down:** was it clear why the page asks for your password again, immediately after you signed in?

## 5. Drive, documents and sharing

Steps 8 to 11 need the second account, if possible on a different computer. That account must open mail or drive one time first.

1. Open **drive**. **Expect:** "my drive", "shared files", "trash" and the storage that you use.
2. Press **+ new**, then **new folder**. Give it a name, and open it. **Expect:** the path of the folder above the list.
3. Drop a small text file and a `.docx` file on the page. Then press **+ new**, **upload folder**, and choose a folder that has files.
   **Expect:** the correct names, and the same folders.
4. Make a document from **+ new**. **Expect:** WordCraft opens. If it shows a start screen, choose the blank document. Type a line,
   save, and close it. **Expect:** the file is in this folder. Open it again. **Expect:** your line is there.

   Do the same with a spreadsheet and a presentation. Also press **documents** on your home page: that file goes to "my drive".
5. In the menu of a file, use **rename**, **move** and **move to trash**. Press **undo**. **Expect:** the file comes back.
6. Put a folder that has a file, and one more file, in the trash. Open **trash**. Use **restore** on the folder, and **delete
   forever** on the file. **Expect:** the folder comes back with the file in it.
7. From a different folder, search for a file by its name. **Expect:** drive finds it.
8. In the menu of the folder that has your document, press **share**. Type a name that does not exist. **Expect:** a clear message, and no change. Then type the
   name of the other account. **Expect:** the folder is in "shared files", the original is in the trash, and a message says so.
9. As the other account, open **shared files**, and open the document. Change it and save. **Expect:** the first account sees the
   change after it loads the page again.
10. Open the same document in both accounts, and save in both. **Expect:** the second one gets "Someone saved a newer version", and can
   press **keep a copy**. No work is lost.
11. As the owner, press **people**, then **remove**, while the other account has a document open. Then the other account saves.
    **Expect:** "You no longer have access to this folder." As the owner, open an older file. **Expect:** it opens.
12. Open `/apps` on a computer with a real graphics card, and open each app one time. **Write down** each app that stays black or
    does not start. Do these first, because we have no record of such a test:
    FigCraft, FilmCraft, DesignCraft, PhotoCraft, SoundCraft, MaterialCraft and TextureCraft.

## 6. Forum, boards and games

1. Open the **forum** and sign in with your n3xu5 account. **Expect:** no second password. If the forum asks for
   a name, choose one. Write a topic and a reply. Do it again
   with JavaScript off. **Expect:** it works.
2. Open **private boards** (`/boards`). Make a board, add the other account, and write a topic. Reply as the other account.
   **Expect:** both see it. A person who is not a member of the board cannot open it.
3. Sign out, and open **games** (`/games`). Play some moves of checkers against the computer, and then with two persons on one
   device. Make a bookmark in a game, and open it later. **Expect:** the game is as you left it.
4. Open `/credits`. **Write down** each person or project that is not there.

## 7. Mail

1. Send a letter from a different mail service to `<handle>@n3xu5.art`. **Expect:** it is in your inbox, and you can read it.
2. Reply to it. **Expect:** the reply arrives.
3. Search for the sender. **Expect:** the list shows only the letters that match.

## 8. Recovery

1. Open `/mail/keys`. Press **new recovery phrase**, and keep the twelve words in the password manager.
2. Press **stop using my password for this**.
3. Sign in from a browser profile that never opened n3xu5, and open mail. Type your password. **Expect:** a refusal. Type the recovery
   phrase. **Expect:** your inbox.

## 9. Report a problem

1. Open `/report`. **Expect:** "choose one" is selected, and there is a warning that you must never attach abusive images.
2. Choose **spam**. In "where", write `testrun, please ignore`. Press **send report**. **Expect:** "report sent" and a private link.

**Do not choose "sexual material involving a child", "human trafficking" or an intimate image for a test.** These send an alarm to
an admin, and for two of them the machine can hide an address immediately.

3. Later, an admin looks for the report in the support queue at `/admin`, and closes it.

## 10. A phone, and Tor Browser

1. On a phone, do parts 1 and 3, steps 1 to 4 of part 5, and step 3 of part 6. **Write down** what is cut off, too near, or
   difficult to press.
2. Optional: in **Tor Browser**, set the security level to "Safest". Open the front page, `/terms` and the sign-in page. **Expect:**
   they work with no JavaScript. Pages that encrypt say that they need it.

## 11. Leave

1. Open **account**, and go to "delete your account". Type a wrong handle, and press **delete my account forever**. **Expect:** "type
   your handle exactly to confirm; nothing was deleted". If the page asks you to sign in again, do that first. You then have 10
   minutes.
2. Type the correct handle, and press the button again. **Expect:** "account deleted".
3. Sign in again. **Expect:** a refusal.
4. Join with the same handle. **Expect:** "that handle is reserved".

## After the test

Send the list of results to the person or the agent who works on the site. Use one line for each result:
`step · expected · occurred · picture`. That person changes the code or a document for each one, or puts it in `tasks/QUEUE.md`,
and says which.
