# Votes of the whole community (design, 2026-12-30)

**Nova, 2026-12-30:** *"Some votes require the whole community, not just the core/emergency/sensitive team"*. *"Yes, ranked choice voting is a must across the board"*.

**Status:** a design. Nothing is built, and §9 has open questions for Nova. `VOTES.md` is about the votes of n3xu5 core. This document adds the second level. All numbers and lists here are our proposal, not Nova's words.

## 1. The answer in short

1. **Two levels.** Core decides about daily work, emergencies and sensitive matters. The community decides about promises, rules, money and the form of n3xu5 (§2).
2. **One person, one vote, but we cannot prove it.** We ask for no identity, so one person with many accounts can vote many times. We make this difficult and visible, and we say that it is possible (§4).
3. **So a community vote has one brake:** core can send a result back one time, with a public reason. The second vote is final (§5).
4. **Ranked choice,** with the same count as in core (`VOTES.md` §3).
5. **No handles.** With hundreds of voters, a secret vote is possible. A list of who voted how would be a list of the opinions of all members (§6).
6. **We do not build the secret vote ourselves.** We use Belenios, which exists for this (§6).
7. **A community vote is always public,** also its result. Sensitive votes are only for core.

## 2. Who decides what **(open)**

| Subject | Community | Core |
|---|---|---|
| **The promises:** free code and standards, no ads, no tracking, no sale of data, what the privacy page promises | each change that makes a promise weaker | a change that makes a promise stronger |
| **The rules for members:** the terms, what is not allowed, what is free and what costs money | each change that takes something from members | corrections, clearer words, and what a law orders |
| **Money:** what the public donations are for | the plan for each year, one large cost that is not in it, and gifts of money that n3xu5 does not need | payments that are in the plan |
| **The form:** to start the co-op, to join or leave a different organization, to change the country, to close n3xu5 or to give it to other people | always | prepares the text |
| **Core itself** | who represents the members, if core chooses the representative or hybrid form | the seats until then, and the quarterly vote (`VOTES.md` §4.4) |
| **Faults and attacks** | | always |
| **One person:** reports, a held page, a closed account, a seat | | always, with the limits of `VOTES.md` §5.3 |
| **Orders and advice about the law** | | always |
| **Work:** servers, keys, deploys, design, which function is next | can ask with a vote that only advises | always |

- **If a subject is on both sides, the community decides.** If it is not clear, core asks the community.
- **What no vote can do,** in core or in the community: open the private data of a member; take away the power to remove illegal content from the main network; order a thing that the law forbids. A result that says this counts for nothing.

**An emergency.** Core can decide a subject of the community at once, if people or their data come to harm while we wait. Then:

1. Core says so in public on the same day. If the reason is sensitive, it says only that there is an emergency decision, and the date when it ends.
2. The decision ends by itself after 45 days, if the community does not confirm it. A community vote needs 28 days, so there is time.
3. If the reason must stay sensitive for a longer time, the community votes about what it can know: "keep this for 90 days more, yes or no".
4. If the community says no, core takes the decision back as far as that is possible, and says what is not possible.

## 3. The life of a community vote

| Step | Time | What occurs |
|---|---|---|
| **Ask** | | Core asks for it with a core vote. Or members ask: one in twenty of all who can vote, but at least 5. They sign with their handle, in public |
| **Announce** | 14 days | The text, the choices and the list rule are fixed and public. People talk in the forum. The number of people who can vote is public |
| **Vote** | 14 days | Each voter puts the choices in order. They can change their vote until the end |
| **Count** | | The keepers of the keys open the ballots (§6). Everybody can count again |
| **Result** | 7 days | It counts after 7 days, if core does not send it back (§5) |

- **Who can vote:** each member whose account was complete and at least 90 days old on the day of the announcement. An account that is closed because of a broken rule cannot vote. Watch profiles are not accounts, so they do not vote.
- **An account that somebody makes because of a vote is always too late** for that vote.
- **A member who joins or leaves** during the vote changes nothing: the list is from the day of the announcement. A deleted account has no vote.
- **Enough ballots:** 1.5 times the square root of the number of people who can vote, but at least 20. This is the rule of [Debian](https://www.debian.org/devel/constitution), with a minimum added.

  | People who can vote | 50 | 200 | 1,000 | 10,000 |
  |---|---|---|---|---|
  | Ballots that are necessary | 20 | 22 | 48 | 150 |

- **If there are fewer,** nothing changes. Below 50 people who can vote, the vote is only advice, because 20 ballots do not keep a vote secret and one person with five accounts can decide it. Core then decides, and says in public why, if it does not follow the advice.
- **"Keep it as it is" is always a choice.** With a tie, nothing changes. An odd number of voters is a rule only for core.

## 4. One person with many accounts

**We cannot prevent it.** [Douceur showed in 2002](https://www.microsoft.com/en-us/research/publication/the-sybil-attack/) that without a central authority that knows who is who, one person can always be many. n3xu5 does not want to be that authority. Our terms also permit
more than one account for each person.

**The rule:** one person votes one time, with one account. The page says so above the button, and it is a matter of honor. n3xu5 does not look for people who break it, because to look for them means to compare how members use n3xu5.

| Way | What it does | Why, or why not |
|---|---|---|
| **An account of 90 days, before the announcement** | The person must prepare for months, before they know the question | **We use it.** It needs only a date that we have |
| **Public numbers** | The page shows how many accounts can vote, and how many of them started in each quarter. If hundreds came at one time, all people can see it | **We use it.** It shows no person |
| **The brake of core** (§5) | A strange result does not become a decision by itself | **We use it.** It costs some power of the community |
| Pay a small amount to vote | Each account costs money | No. A rich person has more votes, and a poor person has none |
| A phone number, a passport, a face | Finds many of the doubles | No. It is the end of "no legal names", and the numbers and faces can be stolen |
| Members say "I know this person" | Makes a false person more difficult | Not now. It writes down who knows whom, and a group can still invent people |
| **People meet,** and each one gets one token ([pseudonym parties](https://arxiv.org/pdf/2011.02412)) | The best known way without an identity | Later, perhaps at an event. It leaves out people who cannot travel |
| **The list of the co-op** | Each person is a member of the co-op one time, and has one vote | **The way for later** (§8). A co-op must know its members, so a lawyer comes first |

**The honest result:** a patient person with 30 old accounts can add 30 ballots, and nobody can prove it. With 1,000 voters and a clear result, that changes nothing. With 60 voters it can change all.

## 5. The brake

- In the 7 days after the count, core can send a result back **one time.** It needs a core vote, and the reason is public. Examples: signs of many false accounts; a law that forbids it; money that does not exist.
- Then there is a second community vote about the same question, with the reason of core beside it. The same account rule counts, with the date of the first announcement, so no new accounts come in.
- **The second result is final.** Core must do it, or say in public which law or which missing money prevents it.
- Core cannot remove single ballots or accounts from a vote, and cannot stop a vote after the announcement.

## 6. No handles, and how it stays checkable

In core, voters see handles, because a few people decide for all and must answer for it. In a community vote, each person decides only for themselves. A list with handles would tell the operator, and each attacker who gets it, what each member thinks. So nobody sees who
voted how **(open)**.

**We use [Belenios](https://github.com/glondu/belenios)** as a separate server, as we use Lemmy for the forum. It started in 2015, [and its public server had more than 1,400 votes each year in 2020 and 2021](https://dspace.ut.ee/handle/10062/84317).

| | How |
|---|---|
| **Sign in** | With the n3xu5 account ([OpenID Connect](https://github.com/glondu/belenios/blob/master/doc/web.md)) |
| **Ranked choice** | Yes. It mixes the ballots, so nobody knows whose they are, and then opens each order. Our own program counts them (`n3x vote count`), with the method of `VOTES.md` §3 |
| **Who can open the ballots** | The keepers of the keys, together: for example 3 of 5. No person has the full key. At the start, the keepers are core members who do not run the server |
| **My vote is there** | Each voter gets a number and finds it in the public list of ballots |
| **The count is correct** | Everybody can count again |

**What it does not do** ([a study of its security, 2024](https://sstic.org/media/SSTIC2024/SSTIC-actes/belenios_the_certification_campaign/SSTIC2024-Article-belenios_the_certification_campaign-bossuat_brocas_kovacs_gaudry_glondu_cortier.pdf)):

- **It does not prevent false ballots if one person controls both the server and the list of voter keys.** So two different people must have them. With only one person in core, that is not possible.
- It does not protect from a person who stands beside the voter, or who pays for a vote.
- If enough keepers work together, they can open single ballots before the mix. If too many lose their key, nobody can count.
- It has no certificate. The team tried in 2024 and saw that the test must also include the website.
- **It needs scripts.** With scripts off, a member can use a form on our own page. Our server then makes the ballot, and sees it for a moment. The page says so.

**So a community vote needs core with at least 5 people first:** one for the server, a different one for the list of voter keys, and 3 of the others as keepers, or more. Before that, a community vote is only advice, with the simple page of §7.

## 7. Before that: advice

As long as there are fewer than 50 people who can vote, or fewer than 5 in core, the page of a community vote says **"advice"** in large letters. It uses the function of `VOTES.md` with these differences:

- The ballots are sealed to the core members. The server deletes the link to the account when the count starts, and the voters see only the winner and the table of pairs.
- The page says: "Core members can open the ballots. A person who also runs the server can find out who voted how. Vote only if this is all right for you."
- Core decides. If it does not follow the advice, it says why in public.

This is honest, and it needs almost no new code. It also shows if members want to vote.

## 8. The co-op

n3xu5 is ["a co-op in the making"](https://n3xu5.art/terms). In a co-op, [each member has one vote](https://ica.coop/en/co-operatives-give-people-voice), and the law of its country says which decisions belong to the members. So when the co-op starts:

- The list of voters is the list of the co-op. It replaces the rule of 90 days, and it is the best answer to §4.
- The co-op must know who its members are. Where the law permits it, that list stays apart from n3xu5: the co-op gives each member one voter key, and n3xu5 learns no legal name.
- §2 and the minimum number of ballots go to a lawyer, because the law of the country comes first.
- A member of n3xu5 who does not join the co-op can still give advice (§7).

## 9. Questions for Nova

1. **Which subjects always go to the community?** Pick: the table in §2.
2. **Can nobody see who voted how in a community vote?** Pick: yes, hidden, different from core.
3. **The brake of core in §5.** Pick: one time, with a public reason.

## 10. The parts of the build

After V-1 to V-4 of `VOTES.md` are live.

| | Work | Done when |
|---|---|---|
| **CV-1** | The page "votes" gets the second level: ask, announce, sign, the public numbers of accounts | A member account that is 89 days old on the day of the announcement cannot vote, and one of 90 days can |
| **CV-2** | Advice (§7) | The simple vote works with scripts off. `tests/operator_blind.rs` gets a mark |
| **CV-3** | Belenios beside n3xu5, sign-in, our count, the form for scripts off. **Separate security review, and a test vote with false data first** | 5 test people open a vote with 3 of 5 keys, and a person with no account counts it again |
| **CV-4** | The list of the co-op | After a lawyer |
