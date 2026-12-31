# Notices to a member about something of theirs

Nova asked on 2026-12-30 how a member hears about a removal. Before this, nobody told them. They saw it only if they
opened the list of their own pages.

## 1. When a member gets a notice

A member gets a notice when a page, a site or an image of theirs is hidden, removed or shown again after a report. This
is for all reports, and not only for intimate images. The notice says:

- what it is about: the name of the page or the site, and the address of the image on that site
- what we did, and the date
- if our machine did it or an admin
- the rule, in the words of the terms
- how to ask us to look again: on the support page, which only admins can read

It never says who reported it, and it does not say that there is a person in the image who asked for it.

## 2. Where it is

- **On n3xu5.** The notice stands at the top of the account page. The start page says that there is one until the member
  reads it. This always works.
- **By letter.** A letter goes to the member's n3xu5 mailbox, and to their outside address if they gave one for sign-in.
  The letter says only that there is a notice. It names no page and no rule, because the letter goes through the servers
  of other companies. It has no link, because a false letter can have one.

The letter comes from `moderation@` only if that address receives mail (`ROLE-MAILBOXES.md`). If it does not, the letter
comes from the usual sender, and says that nobody reads an answer. The same applies if nobody holds that inbox.

## 3. When we send no notice

**A child is possibly in the image.** A notice can warn a person whom the police must find first. So the owner hears nothing
after a report of child abuse, or an intimate report with the box "less than 18 years old". This holds for all that the report
names, also if nothing was held, or if an admin lifts the hold. If the report names only the member, it holds for all their
things.

It ends only when an admin closes that report as a mistake or as false. For an intimate report with the box, an admin takes
the tick away too.

**A notice can put a person in danger.** The person who reports can tick a second box: "A notice can put the person in the
image in danger. Do not send one." Nova approved it on 2026-12-31. The admin sees it on the ticket.

**An admin decides so,** if they find one of these two later or if the police ask for it.

In each case no other report about the same thing sends a notice. If the report names only the member, it holds for all their
things. After an intimate report, a report about a copy of the same image sends no notice too. A report of child abuse keeps no
fingerprint of the image, so a report about a copy in a different place can send one.

An admin can take the tick away on the ticket or on the safety page. The decision stays, and the owner hears how it is then.
If nobody does this, the silence stays, also after the closed ticket is deleted. For this we keep only whom and what the report
names, and the fingerprint of the image. We do not keep the words of the person who reported.

**What we answer.** The page of the member shows that the thing is hidden after a report, as before. If they ask why they got
no notice, an admin says only this: "We hid it after a report. We do not send a notice each time." It is true for each case.
An admin never says that a person asked for this.

**The limit.** The owner can still see that the thing is hidden, and can think of the person in the image. The box stops the
notice and the letter, and nothing more. So the report page says below the box: "The person who posted the image can still see
that it is hidden." Nova approved this on 2026-12-31.

The page of a site says the same for each reason. But after a report of child abuse we must keep the evidence. That site cannot
change or be deleted, so its page has no buttons for this, and its owner can see that.

## 4. How it works

No place in the code that hides something writes a notice. `tell` (`crates/web/src/apps/notices.rs`) compares two things:
what is hidden now, and what each owner heard last. If they differ, it writes a notice. It runs after each decision, and
once an hour. Thus a member does not get the same notice two times.

If the owner must hear nothing, `tell` writes a silent row. Nobody sees it, and it is not in the export. It is there so that
the same change is not new when the silence ends. "Is shown again" is written only when nothing else hides the thing.

We keep a notice for half a year. The last notice about a thing that is still hidden stays. The export of a member has
their notices.

## 5. What it does not do

- The forum, the chat and the git server are other programs. If an admin removes something there, the admin must write to
  the member.
- Only the person who made a site gets the notice, not all its editors. They see on the page of the site that it is hidden.
- If a copy of a removed image goes, the owner of the copy sees it on their page, but gets no notice.
- If a member deletes a site, the notices about it stay with its old name.
