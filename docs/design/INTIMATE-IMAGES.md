# Reports of intimate images

Written 2026-12-30. The code: `crates/web/src/apps/intimate.rs`, migration 0054. The tests: `crates/web/tests/intimate.rs`.

**The purpose.** A person sees an intimate image of themselves on n3xu5, real or made by a computer, and did not permit
it. They can report it with no account. n3xu5 hides it at once, an admin gets an alarm, and it is removed in 48 hours at
the latest. n3xu5 does this for each person, in each country.

## 1. What a report must have

The TAKE IT DOWN Act of the United States (Public Law 119-12, section 3) gives a list for a valid request. We ask for
this list and for nothing more:

| The law asks for | Our question |
| --- | --- |
| a signature of the person, or of someone who may act for them, on paper or electronic | "your signature", and "who is in the image?" |
| the image, and enough information to find it | "where is it?" |
| a short statement, in good faith, that the person did not permit it, with information that helps to see this | the box with the statement, and "can you tell us more?" (optional) |
| a way to contact the person | "how can we contact you?" |

The law also asks for a notice in plain words that is easy to find, for the removal not later than 48 hours after the
request arrives, and for a reasonable effort to remove known identical copies. The Federal Trade Commission recommends
more ("Complying With the Take It Down Act"): no account, a number for each request, an answer that says what we did and
why, and fingerprints, so that a removed image does not come back. All of these are in this design.

We added one question that the law does not ask: was the person less than 18 years old in the image? If yes, the report
is also a report of child abuse (CP-11): the page is held and kept, and nobody looks at it.

A person who does not want to give a name or a contact can use the usual report. An admin reads that too.

## 2. Hide at once: the choice and its cost

Two good things are against each other here:

- **Hide at once** helps the person in the image. People can copy an image each hour, and nobody can undo that. The cost:
  a false report can hide any page until an admin decides.
- **Wait for a person** protects the page. The cost: a real image stays up while the admin sleeps.

**Nova, 2026-12-30: "Hide it at once."** The reason, in Nova's words: *"Simply on the argument that false reports are far
more rare than real ones, and the damage control of an immediate hold is safer. If that becomes an untenable system,
we'll rework with what wisdom we've gained at that juncture"*.

These limits make a false report cost less:

- A report must have a signature, a statement and a contact.
- It names 5 addresses at most (`limits.abuse.max_auto_holds`). If somebody goes around this limit, the machine hides
  nothing, and a person decides.
- An address hides only what it serves (as D-55). The address of an image hides that image, and each later file at the
  same address. The address of a page hides that page. The address of a page on a member's site hides that site, because
  the machine cannot know which image it is. If the report also gives the address of an image there, the front page of
  the site does not count.
- A name, a mail address, a page that the sender cannot read, or a site that is not published hides nothing, so a guess
  shows nothing. A private link hides its page. A member who is signed in can report a page for members only.
- If 20 things are hidden and wait for a decision (`limits.abuse.max_hidden_waiting`), a new report does not hide
  anything for 36 hours, and the alarm says so. One liar cannot hide all of n3xu5 in a minute. The cost: in such an
  attack, a real report also waits, until an admin decides.
- The owner sees that the page is hidden, and can write to us. An admin can show it again with one button.

**So that a later review has facts,** `/admin/safety` has a count: all reports, how many were removed, how many were shown
again, and how long a decision took. It has no names and no addresses.

**What an admin cannot do:** look at a hidden page before the decision. The admin has the report and the words of the
owner. This protects the admin, and it makes a false report harder to see. If this becomes a problem, build a view of
the words only, without the images.

## 3. The 48 hours

| Hours after the report | What occurs |
| --- | --- |
| 0 | The address is hidden. The first alarm. |
| 12, 24 | One more alarm, if nobody has decided. |
| 36 | One more alarm. Copies of the image are not served from now on. A report that had to wait is hidden now. |
| 44 | The last alarm. |
| 48 | The end of the promise. The admin page then says how long ago that was. |

The time is part of the question that the database answers at each request (the views `hidden_now` and `blocked_images`).
Thus no job must run to keep an image hidden. Only the alarms need the hourly job.

An alarm says the number of the report, the time left, and if the machine could hide something. It does not say what the
report is about, because the alarm goes through the service of another company. `/admin` shows the time left at the top.

**Later: an alarm from our own Android app.** Today the alarm goes to the phone through the ntfy app, and it possibly does not
wake a person at night. An alarm that does this needs more of our Android app. Nova puts that work in 2027-01-06 to
2027-01-11 (said on 2026-12-30). Until then, one silent night does not break the 48 hours: there are five alarms in the first 44 hours.

The machine cannot hide things in the forum, the chat or the git server, because these are other programs. There, only a
person can keep the promise: open the report, and delete the post, the message or the file by hand.

## 4. Copies

**We do not search.** A copy is found when somebody asks n3xu5 for it:

- **A file on a member's site or in a draft.** The site already has a fingerprint (SHA-256) of each file. Before the server
  sends a file, it compares this fingerprint with the removed ones.
- **A page of a member with images written into it** (`data:image/…`). Before the server sends the page, it calculates the
  fingerprints of these images. Images smaller than 1 KB do not count: they are dots and icons.

This also stops a copy that somebody uploads later. The fingerprint stays when the account of the owner is deleted. If the
report named only a page of a member's site, there is no fingerprint: the site is hidden, but copies are not found.

**A report must not become a weapon.** Somebody can copy a picture of another member, put it on their own page, and
report the copy. Then the original is hidden too. Three rules make this harder:

- Only a file that starts as a photo or a video does gets a fingerprint. A copy of a page or a style sheet that is
  called "image" does not.
- If a page has more than one image, copies are hidden only after a person decides.
- The admin sees how many other sites have the same images before the decision.

**What we cannot see:**

- Files, group files and mail are sealed. The server has no fingerprint of what is in them, and we do not want one.
- An image that somebody changed (smaller, cut, a different format) has a different fingerprint. PDQ and lists of others
  (StopNCII, NCMEC) can help here. They are in CLEAN-WITHOUT-ID.md §7 and are not built.
- Images inside the HTML files of a site, images that a page loads from other servers or makes with a script, and SVG
  drawings.
- A browser can keep an image from a member's site for 60 seconds after it is hidden.
- The forum, the chat and the git server.

## 5. Who sees the report

- The report is a ticket, sealed as each ticket (OPERATOR-BLIND.md §3), after a spare key was tried. An admin must open it to
  read it, and each opening is written down.
- The ticket has no account on it, also if the person is signed in or answers on the private link while signed in.
- The owner of the page learns that the page is hidden after a report. They do not learn who sent it.
- The report is deleted 30 days after it is closed. A row with its number, its times and the decision stays, for the count.
  For a removed image, the fingerprint and the place stay too. If nothing was removed, the fingerprint and
  the place are deleted with the report. They stay if the report asked for no notice (NOTICES.md).
- If the owner deletes a site and makes one with the same name, the address stays hidden.

## 6. Questions for a lawyer

1. Is the name that a person uses each day a valid signature, or must it be the legal name? (The page asks for "your name".)
2. Do the 48 hours start if a part of the request is missing?
3. Is it sufficient that nobody can open the image, or must we also delete the stored file? And the copies in backups?
4. How long must we keep a report, to show what we did?
5. May we keep the fingerprints with no end date?
6. If the person in the image is a child: the image must be kept for the authorities and it must be removed. Is "nobody can
   open it, and it is kept unchanged" correct for both?
7. If a child is possibly in the image, may we ever tell the member that we removed something of theirs, and when? Until we
   know, we send no notice (`NOTICES.md` §3).
8. For an adult, may we tell the member at once that we hid the image, or can this put the person in it in danger?
