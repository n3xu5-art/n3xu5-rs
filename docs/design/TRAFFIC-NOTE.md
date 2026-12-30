# A gentle note about donations, for much traffic (design, 2026-12-30)

**Nova, 2026-12-30:** *"If anyone is using hella bandwidth start prompting them gently for donos"*.

**Status:** design. Nothing is built. It is one small part that each page can use. Published podcasts are its first user, then Watch, then Drive.

**It must wait for a lawyer.** The money plan for 2027 says that to ask the public for donations waits for the first visit, planned for February 2027. This note asks for a donation, so it waits too. The code can be ready before. It stays off
until that answer, and until Nova says yes on a deploy day.

## 1. What the member sees

One note, only for that member, on the page that uses the traffic:

> Your shows sent 620 GB this month. At our host's price for extra traffic, that is about €1.24. If you like n3xu5 and can spare something, [here is how to give](/finances). Nothing changes if you don't.
>
> [Not now] [Don't show this again]

- **At most one time a month.** It stays on the page until the member presses "Not now". Then it is gone for that month. "Don't show this again" removes it for good, and the account page can turn it on again.
- **It changes nothing.** No limit, no slower service, no mark at the account, no list. The admin pages do not show who saw it.
- **We do not connect a donation to a member's use,** and we do not ask if the member gave.
- It is a part of the page and not a window over it. A screen reader reads it as normal text after the main content. It works without JavaScript.
- We send no mail and no message.

## 2. Who sees it

| Traffic | Who sees the note | Never |
|---|---|---|
| Published podcasts | the publisher, on "My shows" | the listeners |
| Watch | the owner of the link, on `/watch` | the people who watch, a child's profile, an unfinished account |
| Drive | the member who downloads their own files. For a link that is open to others, the member who made it | the people who open the link |
| Podcasts through "Hide my address" | nobody | We do not count this for a member, because it would show how much a person listens. One hour each day is only 1.7 GB a month |

## 3. When

The note starts when the sum of a member's traffic out in one month, for all parts together, is `note_share` of what the host includes. It shows on the page of the part that used the most. The start value is one tenth.

| | Value | Source |
|---|---|---|
| Included each month | 5 TB or 20 TB, for our size of server | [Servers.guru's plans](https://servers.guru/netherlands-vps/). **We do not know which plan ours is.** Nova can see it in the account there |
| Price above that | €2 for each TB | [Servers.guru's answers](https://servers.guru/faq/) |
| The note starts at | 500 GB (with 5 TB) or 2 TB (with 20 TB) | one tenth: ten such members use all that we pay for |

500 GB is approximately 8,700 downloads of one hour of sound, or 110 hours of a film at 10 Mbit/s. The amount in the note is the traffic at the price above the limit. It is small, and the note says the true number: a large number would be a false reason to give.

The three values are the operator's (`[traffic_note] included_gb`, `price_per_tb`, `note_share`). Without this section in the config, the note is off.

## 4. What is counted

Watch already counts the bytes of each link and month (`media_usage`, in `media::flush`), and it keeps two months. We do not add a second counter. The same code becomes the one counter for all:

- `media_usage` becomes `traffic_usage`: one row for each member, part (`watch`, `podcasts`, `drive`) and month, with the bytes. A member has one Watch link at most, so nothing of Watch is lost, and its rows move with the migration.
- The counter is in the code of Watch now and exists only if Watch is on. T-1 moves it out.
- It never has what was sent, to whom, or when. It keeps two months, as today. The rows go when the account goes.
- Drive is new in this counter. For Drive, it has one number for each member and month, and no file. This is something new that we store, so **the privacy page needs a line before Drive joins**, and Nova approves it.
- The member sees their own number. The admin pages show Watch as today and nothing for the other two.
- The choice of the member is one new field: the month of "Not now", or "off".

**A text for the privacy page,** for Nova to change or approve: "How much you download from Drive and how much your shows send, as one number for each month, for two months. Not which files, and not who heard a show."

## 5. When the note does not show

- `/finances` has no donation address. Today that page says "not set up yet" for each coin that has none.
- The member turned it off, or it was there this month.
- The account is unfinished, or is a child's profile.

n3xu5 takes only crypto (Nova, 2026-12-24: "we don't touch fiat"), and `/finances` says how.

## 6. The parts

| | Part | Done when |
|---|---|---|
| **T-1** | One counter for all (§4), for Watch and shows | The numbers of Watch are the same before and after the migration. No name of a film or episode is in the table |
| **T-2** | The note, off | One time a month and no more. "Don't show this again" is kept. A listener, a guest and a child's profile never see it |
| **T-3** | Drive in the counter, with the line on the privacy page | Nova approves the line |
| **T-4** | On | **The lawyer's answer, an address on `/finances`, and Nova's yes** |

T-1 comes with part U-4 of `PODCAST-PUBLISHING.md`, or earlier if Watch needs it.
