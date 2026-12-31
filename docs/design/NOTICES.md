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
comes from the usual sender, and says that nobody reads an answer.

## 3. When we send no notice

If a child is possibly in the image, we send no notice. A notice can warn a person whom the police must find first.

- A report of child abuse, or an intimate report with the box "less than 18 years old": the machine sends no notice.
- An admin can also select "send no notice", if they find this later or if the police ask for it.
- While something is held (CP-11), its owner hears nothing about it.

The page of the member shows that it is hidden in each case, as before.

## 4. How it works

No place in the code that hides something writes a notice. `tell` (`crates/web/src/apps/notices.rs`) compares two things:
what is hidden now, and what each owner heard last. If they differ, it writes a notice. It runs after each decision, and
once an hour. Thus a member does not get the same notice two times.

We keep a notice for half a year. The last notice about a thing that is still hidden stays. The export of a member has
their notices.

## 5. What it does not do

- The forum, the chat and the git server are other programs. If an admin removes something there, the admin must write to
  the member.
- Only the person who made a site gets the notice, not all its editors. They see on the page of the site that it is hidden.
- If a copy of a removed image goes, the owner of the copy sees it on their page, but gets no notice.
