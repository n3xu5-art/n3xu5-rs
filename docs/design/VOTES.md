# Votes: ranked choices, for n3xu5 core and for groups (design, 2026-12-30)

**Nova, 2026-12-30:** *"at least for n3xu5 core, that's us, voting members should always be odd, including vote-counts after dropping those
abstaining"*. For an even count, Nova chose *"Reserve votes"*. *"Once we reach or surpass a baker's dozen voting members, a re-vote happens
quarterly on representative vs direct vs hybrid democracy"*. *"Yes, ranked choice voting is a must across the board"*. After a vote closes, the voting members see who voted how: *"show the user
handles"*. The reason: *"we exist in the digital world, a computer cannot commit harm, so the reputation vulnerability of handles is sufficient"*.
About results: *"Keep votes internal if deemed sensitive with specific choices of no more than one year for something to be disclosed, always as soon as practically safe or ethically required. Maybe decided as
part of the vote process itself. Some votes require the whole community, not just the core/emergency/sensitive team"*. `COMMUNITY-VOTES.md` is about the last sentence.

**Status:** a design. Nothing is built. The build starts after the work in `WEB-AND-APP.md`. §13 has the questions for Nova. A line with **(open)** can change with an answer.

**Words.** A **voting member** has a seat in n3xu5 core. A **reserve member** has no seat, and votes only when n3xu5 asks (§4). A **voter** is a person on the list of one vote. A **choice** is one line
on the ballot. A **ballot** is the choices of one voter, in order. The **operator** is a person who runs n3xu5's server and can read its disk.
A **handle** is what a member is called in n3xu5. The vote pages and this document never say "name" for it, because a reader can think of a legal name.

**What exists today.** n3xu5 has no votes, polls or ballots (search of the code, 2026-12-30). A project event has "approve" and "disapprove" (`calendar.rs`). That is a
count of opinions: it has no list of voters, no end and no result. It stays as it is, and no page must call it a "vote".

## 1. The answer in short

1. **Each voter puts the choices in order.** With two choices, that is the same as to pick one.
2. **The count compares the choices two at a time.** The choice that wins against each other choice is the winner. If there is none, the weakest choice drops out, and the
   count starts again (§3).
3. **An odd count makes this method almost free of ties.** It does not do that for a plain runoff (§3.3).
4. **The reserve member votes only after the close, and only if the count is even.** So there is no unopened ballot to protect (§4).
5. **The server gives no ballot to anybody before the count starts.** §7 says who could still look earlier. After that, the voters see all ballots, and the device of each voter counts again.
6. **After the count, the voters see each ballot with the handle of its voter.** The public sees the result, but not who voted how (§5).
   A sensitive vote becomes public later, after one year at most (§5.3).
7. **Core has its own list of seats.** Boards and shared folders use the same function without seats (§10).

## 2. One vote, from start to end

| Step | Who | What occurs |
|---|---|---|
| **Open** | Any voter of the group | Writes the question, 2 to 10 choices, with "keep it as it is" included, and the closing time. n3xu5 fixes the list of voters. Each person on it must have keys (`KEYS.md`). The page shows the handles of those who have none |
| **Vote** | Each voter | Sends a ballot, or abstains. Can change it until the close |
| **Close** | The clock of the server | No more ballots. If each voter answered, the person who opened the vote can close it earlier |
| **Reserve** | The reserve member | Only with the rule "odd", and only if the number of ballots is even (§4) |
| **Count** | The device of each voter | Opens the ballots, examines them, counts, and shows the result (§6) |

- **After the start, nobody can change** the question, the choices, the list, the rules or the closing time. If one is wrong, the person who opened the vote cancels it and opens a new one. Its
  ballots are deleted unopened, and the page keeps the question, "canceled" and the day (not for a sensitive vote, §5.3). The voters also see who did it. After the close, nobody can cancel.
- **Time in core:** 7 to 30 days, 7 if nobody chooses. In other groups: one hour to 30 days, 3 days if nobody chooses.
  Three kinds of core vote are shorter: an emergency (1 day, and 1 day for the reserve member); "make it public now" (§5.3) and the brake of a community vote (`COMMUNITY-VOTES.md` §5), each 3 days, and 3 days for the reserve member.
- **"Keep it as it is" is always a choice in core.** The person who opens the vote says which choice is the present state. If none is, the page adds this one. So a voter who
  likes no proposal can say so, and does not need to abstain. Debian does the same with ["None of the above"](https://www.debian.org/devel/constitution).
- **When a vote gives no winner, nothing changes.** This is the rule for a tie, for too few ballots and for a canceled vote.

**Members who join or leave during a vote.** The list is the list of the first moment.

- A person who joins later votes in the next vote.
- A person who leaves after they sent a ballot: the ballot counts. They cannot change it, and they cannot see the ballots later. If they delete their account, the
  ballot stays, and the page shows "deleted account". But the handle stays inside the ballot until n3xu5 deletes it (§9), and in the files that voters saved. The page says this before a person votes.
- A person who leaves before they sent one has no ballot. This is the same as no answer.
- If somebody stole an account, the vote is canceled and starts again. n3xu5 does not remove single ballots, because a person who can do that can change a result.

## 3. The count

### 3.1 The method

1. Compare each pair of choices. On each ballot, the higher one of the two gets the vote.
2. If one choice wins against each other choice that is still in, it is the winner.
3. If there is none, some choices beat each other in a circle (or two are equal, if the count is even). For each ballot, find the highest choice that is still in, and count these. The choice
   with the fewest drops out. Go to step 2.

This is **Benham's method**, one of [four methods](https://votingmatters.org.uk/ISSUE29/I29P1.PDF) that James Green-Armytage compared in *Voting matters* 29. They join the comparison in pairs (Condorcet)
with the runoff (Hare). Of all methods that he tested, these four and the plain runoff were the hardest to cheat with a false order.

**It is ranked choice voting.** The ballot is the same as in each runoff, and the rounds of step 3 are the runoff: the last one drops out, until one wins. Step 2 comes before each round and saves a choice that most
voters like better than each other one.

### 3.2 Why not a plain runoff

**It can drop the choice that wins against all others.** Five voters, three choices:

| Voters | First | Second | Third |
|---|---|---|---|
| 2 | A | B | C |
| 2 | C | B | A |
| 1 | B | A | C |

A plain runoff drops B, which has one first place. Then A wins against C with 3 to 2. But 3 of 5 voters like B better than A, and 3 of 5 like B better than C. Our method picks B. This
[occurred in Alaska in August 2022](https://arxiv.org/abs/2303.00108).

**It often needs a random draw to drop a choice.** Seven voters: 3 put A, B, C; 2 put B, C, A; 2 put C, B, A. B and C both have two first places. If C drops out, B wins. If B drops out, C wins. A coin would
decide the vote. In pairs, B wins against A with 4 to 3 and against C with 5 to 2, and no coin is necessary.

### 3.3 What an odd count does, and what it does not do

An odd number of complete ballots has **no tie between two choices**. It does not prevent a tie for the last place in a round: 5, 4 and 4 is odd, and so is 3, 2 and 2. A plain runoff uses those
places in each vote. Our method uses them only when the choices make a circle.

How often do the ballots not decide, if each order has the same probability?

| Voters | 3 choices: plain runoff | 3 choices: Schulze | 3 choices: **ours** | 4 choices: plain runoff | 4 choices: Schulze | 4 choices: **ours** |
|---|---|---|---|---|---|---|
| 3 | 22% | 6% | **6%** | 37% | 11% | **9%** |
| 5 | 0% | 7% | **0%** | 12% | 14% | **1%** |
| 7 | 13% | 7% | **0%** | 21% | 14% | **less than 0.1%** |
| 9 | 9% | 7% | **1%** | 19% | 14% | **2%** |
| 13 | 9% | 6% | **0%** | 18% | 13% | **0.2%** |

"Does not decide" means that a tie changes who wins. The runoff and our method with three choices are exact numbers, from each possible set of ballots. The others are from 40,000 random votes for each line. Real voters
agree more than random ones, so real ties are less frequent.

**Schulze** is the method that Debian uses in a similar form. It is good for a thousand voters. With few voters, two results of a circle are often the same (3 to 2 and 3 to 2), and then
[Debian asks its leader to decide](https://www.debian.org/devel/constitution). We do not want one person who decides.

### 3.4 Ties

These rules decide who drops out in step 3:

1. **Two choices tie for the last place:** the one that loses against the other drops out. With an odd count, this always decides. If they are equal, go to rule 3.
2. **Three or more tie for the last place:** add the votes that each gets against the others of the tie. The lowest drops out. If two or more are the lowest, but not all, use rule 1 or 2 again with only those.
3. **All are equal:** the ballots do not decide. The page says "tie", and nothing changes. The simplest case is three voters who make a perfect circle: A B C, B C A, C A B. No fair method can pick one of these.

After a tie, the voters talk and open a new vote. The first version has no random draw. If a group needs one later, [RFC 3797](https://www.rfc-editor.org/rfc/rfc3797) has a public way to do it that each person can check.

### 3.5 Complete ballots

- **With the rule "odd", a ballot has all choices, and no two have the same place.** Core always has this rule. If a voter could leave out two choices, that voter would abstain between these two, and that pair could have an even count.
- **Without that rule,** a voter can leave choices out. They are all in the last place, equal. So a tie between two choices is possible, and the page says so.
- **Two choices:** the page shows two buttons and no order. The ballot and the count are the same.

One vote fills one place. To fill more places at one time, for example five representatives, a different method is necessary (§11).

## 4. The odd count and the reserve member

These rules are the rule "odd". Core always has it. A board or a shared folder can choose it.

### 4.1 Seats

- **The number of seats in core is always odd.** One seat is odd too, so core can use this from the first day.
- **An even number of people means: one of them is the reserve member.** Two people are 1 seat and 1 reserve. Eight people are 7 seats and 1 reserve. If nobody chose the reserve member, it is the newest person.
- **If a voting member leaves,** the reserve member takes the seat until core chooses a new member. If there is no reserve member, the newest voting member becomes the reserve member. So the number stays odd, and core can always vote.
- **If a new person comes,** they are the reserve member first. If there was one already, both get a seat.
- **The best size is an even number of people.** Then there is always a reserve member. With 3 seats and no reserve member, one abstention stops a vote. The page says this before a vote opens.
- **Who changes the list?** An admin enters the change and the number of the vote that decided it. Each voting member sees each change on the page, with the day. It is a list of its own, so no owner of a group can add or remove a person.

**One line on the page where a person takes a seat:** "The other voting members see your handle beside each of your votes. A handle protects you only if nobody can link it to you in other places. A new account with a new handle for this seat can help against people outside core. It does not hide you from the voting members who know you, or from the operator."
The page also says that one person has only one seat. n3xu5 cannot see if two accounts are one person, so core must know its members.

Only "always odd" and "the reserve member votes" are Nova's words. The other lines are our proposal **(open)**.

### 4.2 At the close

A voter sends a ballot, abstains, or does not answer. The last two are the same for the count. The page asks for an answer, because then the vote can close earlier.

**First: are there enough ballots?** More than half of the seats must send one: 1 of 1, 2 of 3, 3 of 5, 4 of 7, 7 of 13. If there are fewer, the vote has no result, and nothing changes. **Then: is the number odd?**

| Number of ballots | What occurs |
|---|---|
| Odd | The count starts. The reserve member is not asked, and no vote of theirs exists |
| Even | The page says "the count is even". The reserve member has 3 days to send a ballot. **The server gives no ballot to anybody before that,** also not to the reserve member |
| Even, and the reserve member does not vote | The next reserve member has 3 days, if there is one. If not, the vote has no result, and nothing changes |

- A person who was the reserve member when the vote opened stays so for this vote, also if they get a seat before the close.
- After the count starts, a reserve member sees the ballots as each voter does, also if nobody asked them. They can take a seat at any time, so they know how core decides.

**Why after the close, and not at the same time as all others?** A reserve ballot that waits must stay unopened if the count is odd. But the voters have the keys to open ballots, so only the word of the
server would protect it. A ballot that does not exist needs no protection. The cost is a maximum of 3 more days for each reserve member, and only when the count is even.

The reserve member knows that the count is even, but not that there is a tie. With 6 ballots, 4 to 2 and 3 to 3 look the same to them.

### 4.3 A ballot that is not valid

The server cannot open a ballot, so it cannot examine it. It refuses only one with a wrong size, or one that is not sealed to each key on the list. After the count starts, a device can find a ballot with noise, a missing choice or a wrong seal of the vote (§6.1).

- That ballot does not count. The voters see which one it is, and why.
- If the number of valid ballots is then even, the vote has no result, and nothing changes. The reserve member cannot vote any more, because the ballots are open.
- So one voter, or the server, can stop a vote in this way. All voters see the handle of that line. If the ballot has no valid signature, the page says "we do not know who made this ballot", because the server can put noise there.

### 4.4 From 13 seats: a vote each quarter

The question is the form of n3xu5 core: representative, direct or hybrid.

- **n3xu5 opens this vote itself** on the first day of January, April, July and October. The question and the three choices are fixed, and nobody can cancel it.
- The form in use is the present state. With a tie or too few ballots, it stays. Before the first of these votes, the form in use is "direct", because each voting member votes on each question **(open)**.
- Below 13 seats, these votes stop, and the last form stays **(open)**.
- What each form means is not in this document. Core must write it down before the first such vote.

## 5. Who sees who voted how

**The rule (Nova, 2026-12-30): the voting members see each ballot with the handle of its voter, after the count starts.** Before that, all ballots are closed (§7). The reserve members see them too, as §4.2 says (our proposal, **(open)**).

### 5.1 Why handles, and not a secret vote

- **A handle is not a legal person.** Pressure after a vote reaches the reputation of a handle. This is Nova's reason, and it is correct only as long as nobody can link the handle to the person in other places. The page says so (§4.1).
- **A small group cannot have a secret vote.** Two choices, and only the numbers are known. How often can at least one voter calculate the vote of each other person? This occurs when all agree, or when one voter is alone against all others:

  | Voters | 3 | 5 | 7 | 9 | 11 | 13 |
  |---|---|---|---|---|---|---|
  | If each vote were random | 100% | 38% | 13% | 4% | 1% | 0.3% |

  Real voters agree more than random ones, so the true numbers are higher. An order of 4 choices shows even more: there are 24 orders, so in a group of 13 most orders are there only one time.
- **The check is simple and strong.** Each line has a handle, and a signature if it was not sent with scripts off. Each person looks at their own line.
- **Voting members decide about a service that holds the data of other people.** So the other voting members can know how each handle decided.

**What it costs.** A voter can feel pressure later, and a ballot proves a vote to a person who pays or threatens. Debian hid the voters [in 2022](https://www.debian.org/vote/2022/vote_001), because some developers were not comfortable when their
name and their order were public. In n3xu5 they are not public.

### 5.2 What the public sees

**The result of each core vote is public,** if the vote is not sensitive (§5.3). The public sees the question, the choices, the winner and the number of ballots. It does not see who is on the list, who answered, or who opened or canceled a vote. Only the voters see the handles, the table of pairs and
the rounds, because with few voters these numbers give the orders back. If all agree, or if there is one ballot, the winner alone can show a vote.

On boards and in shared folders, the voters of that vote see the handles, and nobody outside the group sees the vote.

### 5.3 Sensitive votes

**Nova's rule:** a sensitive vote can stay internal, but for one year at most, and it becomes public as soon as that is safe, or as ethics require it. The voters choose the time as a part of the vote.

**To open one.** The person marks the vote "sensitive" and chooses the type of reason: a fault that is not repaired, a member, an order or advice about the law, the safety of a person. No other reason is possible. They also write the **public text**: the question and each choice, as the public will
read them later. It has no private data and no handle of a member who did not agree. The voters see the two texts before they vote.

**The second question.** Each ballot of a sensitive vote has one more question, in order of choice too: "when does it become public?"

- **The choices:** now (it is not sensitive), or 1, 3, 6 or 12 months after the close.
- **The date is the first day of a month:** the first one after the time that the voters chose. So it does not show the day of the vote. "Now" is the only exception: the server publishes the public text and the winner when the count is complete. It is the same after a yes to "make it public now".
- **The limit of one year** starts when the vote opens. The latest date is the first day of the month in which that year ends. No choice, no other vote and no button can pass it.
- **With a tie** of two or more dates, the latest of them counts. A text that is public cannot come back, but the voters can still make the date earlier.
- **With no winner for another reason** (too few ballots, an even count, a ballot that is not valid, a canceled vote), the date is the limit of one year.

**Earlier.** These five ways exist:

1. **Each month,** the page asks the voting members: "is the reason still there?" It shows the vote until it is public, so nobody forgets it.
2. **Each voting member can open the vote "make it public now",** for example when the repair of a fault is live. After a "no", the next one is possible after 30 days. This vote is a part of the sensitive vote. It has no line of its own in public, and becomes public together with it.
3. **If the reason was a member,** n3xu5 tells that member about the vote and its result, if the law or the safety of a person does not prevent it. That member can ask for way 2, one time in 30 days.
4. **A duty comes before the vote.** If a fault touched the data of members, or if a person is in danger, those people get a warning at once. The date of a vote never delays it.
5. **A "no" of the community** about an emergency decision (`COMMUNITY-VOTES.md` §2) starts way 2.

**The server publishes it by itself on the date.** Nobody must press a button, and no page has a button to stop it. For this, the server must be able to read the public text and the winner, so the operator can too.

**What the public gets on the date:** the public text, the winner in the words of the public text, the type of reason and the number of ballots. The real question and choices stay with the voters.

**What the public sees before the date: that a sensitive vote exists, and its latest date.** The line comes on the first day of the next month, also for a canceled vote. An open sensitive vote does not show in public.

> One sensitive vote closed in March 2027. It becomes public on 1 October 2027 or earlier. Code of the text: 7f3a…

- **There is no exception to this line.** If a vote could be fully hidden, nobody outside core could know that the rule of one year was broken. The line does not say the type of reason, the subject or the day, so it helps an attacker very little. An emergency decision about a subject of the community is different:
  the public knows about it on the same day (`COMMUNITY-VOTES.md` §2).
- **The code** is a SHA-256 of the public text, its choices, the winner, the type of reason, the latest date and a random number of 32 bytes. When the text becomes public, the random number does too, and each person can calculate the code. The device of each voter does this before, and warns if the line has a different one.
- **What the code does not show:** that the text is true. A text can say almost nothing. Only the voters can object. **If core has only one voting member, and this person is also the operator, nobody else can see that a line or a text is missing.** Then the rule is only a promise.
- **If the voters' devices did not confirm the result after 30 days,** the line says so. The ballots of a sensitive vote stay until it is public, and 90 days more.

**A vote about a member (our limit, not Nova's words, (open)).** The public text gives the decision and the type of reason, for example "a member lost their seat because they broke a rule". It never has the handle or private details, if that member does not agree. In a small group people can guess who it was, and
the page says so to the person who writes the text. All other rules are the same, also the year.

## 6. How a ballot travels, and how a voter checks it

We invent no cryptography. A ballot is an OpenPGP message (RFC 9580) to the data keys of all people on the list, the reserve members included. These are the keys of mail and of groups (`KEYS.md`, `GROUPS.md`). The server
already seals the key of a support ticket to more than one person in this way (`ticket_seal.rs`).

### 6.1 What is in it

- **The order.**
- **The seal of the vote:** a SHA-256 of a random number of this vote, its opening and closing time, the question, the choices, the rules, and the list of people with the fingerprint of each key, as the voter saw them. If the server shows a
  different question to one voter, the devices find it. A ballot from an earlier vote does not fit, also if the question is the same.
- **The number of the ballot** (1, then 2 after a change), so the voter finds it if the server gives out an earlier ballot in place of the last one.
- **The account and the handle of the voter, and the voter's OpenPGP signature** with their data key. The other devices verify it. The account decides whose ballot it is. If the handle changed later, the page shows both.

All ballots have the same size.

### 6.2 The way

1. The device of the voter makes the ballot and sends it. The server saves it, and sees who answered.
2. Until the count starts (§4.2), the voters see only who answered, who abstained and who changed their ballot, with the day and not the hour.
3. Then each person on the list gets all ballots. Their device opens them, examines them and counts. **The page shows what this device calculated,** and not what the server says.
4. Each device also sends its result to the server, for the voters with scripts off and for the public page. The public page shows a winner only when more than half of the people who sent a ballot sent the same result. Until then it says "not confirmed".
5. If a device sends a different result, the voters see whose device it is. **It does not stop the result.** So one voter can neither block a result nor publish a false one.

### 6.3 What a voter checks

| Question | How |
|---|---|
| Is my vote there and correct? | I look at the line with my handle. The device also compares it with the ballot that it sent |
| Did somebody vote in my place? | The list shows the handles of those who sent a ballot. A false ballot has no valid signature. If it says "sent with scripts off", only the person with that handle can know that it is false |
| Do we all have the same ballots? | The page shows six words that come from all ballots. The voters compare them in a call or a chat outside n3xu5. If they are the same, the server gave the same ballots to all |
| Is the count correct? | "save the ballots" gives a file. `n3x vote count` counts it again on a computer that never speaks to our server. A person can also do it with a pencil |

For a signed ballot, the signature decides if the line is correct, so a voter cannot say later "that was not my vote". For a ballot with scripts off, only the word of the voter does. A second vote about the same question is a new vote, with the usual rules.

### 6.4 Scripts off

| | How |
|---|---|
| Read the question and the result | A normal page |
| Vote | A form with one list for each place: "1st place", "2nd place". If a choice is there two times or not at all, the page comes back with the reason. With two choices: two buttons |
| Abstain, change a ballot | A button |
| The seal | **The server seals the ballot when it arrives, and it has no signature.** So the ballot is open in its memory for a moment. One sentence above the button says so. The list shows "sent with scripts off" for the voters, and the voter confirms the line to the others |
| Count again | "save the ballots", then `n3x vote count`, which asks for the passphrase. A form takes its result. If all voters have scripts off, this is the only way to a result |

A voter must make their keys first, and that needs scripts or the app one time. The page says so in one line. **Boards and shared folders need scripts or the app** for all things, so also for votes.

## 7. What the operator can see and change

| | Before the count starts | After that |
|---|---|---|
| **See** | the question, the choices and the public text of a core vote, also of a sensitive one; who is on the list; who answered, abstained or changed, and on which day | the winner of a core vote. In other groups: nothing new |
| **Not see** | the ballots, with the three exceptions below. In other groups: also the question and the choices | the ballots. In other groups: also the result |
| **Change, and the voters can find it** | a false, changed, old or missing ballot; a different question or list for one voter; different ballots for different voters, if they compare the six words | a false result |
| **Change, and only one person can find it** | the ballot of a person who voted with scripts off, or a false one that says so. That person sees a wrong line beside their handle | |
| **Change, and nobody can stop it** | close the function, lose the database, cancel a vote | delete the ballots. The files that the voters saved stay |

**Three ways to see a ballot too early:**

1. **It was sent with scripts off** (§6.4).
2. **The operator changes the code or the keys.** The server gives the browser its code and the public keys of the others (`OPERATOR-BLIND.md` §1, `GROUPS.md` §3). Members can compare the fingerprints outside n3xu5. The app is safer, because its code
   comes from a release.
3. **The operator is also a voter.** They have the ballots on the server and a key that opens them. No trace shows a look. This is true for core as long as a voting member runs the server.

For the third way, two rules for people help. The program cannot enforce them:

- **An operator votes first.** A look is then less useful. It proves nothing, because an operator can also change the days on the server, and can use what they saw to influence others.
- **An operator is never a reserve member.** The reserve member votes last, so a look is worth the most there.

**Later: a seal that opens only at a set time.** [drand](https://docs.drand.love/docs/timelock-encryption/) is a network of separate organizations that gives out a key at a known time.
[Kudelski Security examined it in 2023](https://docs.drand.love/blog/2023/05/26/tlock-security-assessment). Then an operator who is a voter cannot look early. It needs that network at the close, and it does not protect from a quantum computer. We look at it before core has
three voting members.

**We looked at a full system, [Belenios](https://hal-univ-tlse3.archives-ouvertes.fr/INRIA/hal-02066930v1).** It is proven, it can do ranked votes, and it keeps a vote secret if enough of its key holders are honest. It is a separate server, it needs scripts, and it
cannot remove the problem of §5.1. It is a good answer when hundreds of people need a secret vote. Votes of the whole community show handles too (`COMMUNITY-VOTES.md` §6), so nothing needs it now.

## 8. How it looks, on the website and in the app

The rules are those of `WEB-AND-APP.md`: the same words on both sides, small letters for buttons and labels, and the keyboard and a screen reader reach all. The words go into the one source of W-1.

| Place | What is there |
|---|---|
| **votes** (`/votes`) | Core: the open vote first, then the results. All people can read it. A sensitive vote shows there only to voting members. A voting member also has the buttons |
| **votes**, on a board and in a shared folder | The same page, for the group |
| **one vote** | One line that says who sees the handles. The question, the choices, the time that is left in the member's own time zone. For the voters, also who answered, and the buttons |
| **the result** | The winner in one sentence. For the voters, also the ballots, the table of pairs, and each round if there was a circle |

- **Buttons:** open a vote, send my vote, change my vote, abstain, close now, cancel the vote, save the ballots.
- **To put in order:** one list for each place, as with scripts off. Scripts and the app add the buttons "up" and "down". To drag is possible, but never necessary. The order is empty at the start, so n3xu5 suggests nothing.
- **Before a ballot goes,** the page shows it one time in words: "1st: B. 2nd: A. 3rd: keep it as it is."
- **The result in words,** for example: "B wins. More voters put B above each other choice: 3 to 2 against A, 3 to 2 against C." Color is never the only sign.
- **Both sides do the same.** Only "scripts off" is a thing of the website. The app gets votes after it has groups (W-10). Until then, the app opens the website for them.
- **A vote that waits for you** shows as a number on "votes". n3xu5 sends no mail about it in the first version.

## 9. What we keep, and for how long

```sql
vote_seats   (user_id, part, since, by_vote)                 -- core only. part: seat or reserve
votes        (id, group_id, nonce, opened_by, rule, question, question_ct, key_version, choices_n,
              opens_at, closes_at, reserve_until, state, canceled_by, canceled_day,
              reason, public_text, text_nonce, public_from)                -- only sensitive votes. group_id is empty for core
vote_people  (vote_id, user_id, part, key_fpr, answer, answered_day, ballot_no, result)      -- result: what their device calculated
vote_ballots (vote_id, user_id, sealed)
```

`question` is in the open on the server for core. For other groups, the group key seals `question_ct` and `result`. Core is not a row in `groups`, because a group has an owner, a sealed title, and goes away with its owner's account.

| | Core | Other groups |
|---|---|---|
| Question, choices, winner, number of ballots | always. In public at once. For a sensitive vote, the public gets only the public text, on its date (§5.3). It is the record of what n3xu5 decided, and no deleted account removes it | until the group deletes it |
| Ballots, and who answered | 90 days after the close, then deleted. For a sensitive vote: 90 days after it is public | the same, 90 days |
| Ballots of a canceled vote | deleted immediately, unopened | the same |
| Backups | as all other data (`OPERATOR-BLIND.md` §1) | the same |

90 days is almost one quarter, so a voter can still look at the last quarterly vote when the next one starts. "save the ballots" keeps them longer, on the voter's own computer. `/account/export` has the votes in which a member was a voter.

The numbers are limits of the operator (`limits.votes`): 10 choices, 20 open votes for each group, 30 days. `tests/operator_blind.rs` gets a mark in a ballot and in the question of a group.

## 10. Votes on boards and in shared folders

All members of the group are voters. The owner can turn on the rule "odd". Then the newest member is the reserve member if the number of members is even, and §4.2 and §4.3 apply. Without it, there is no reserve member and no minimum number of ballots.

- Each member can open a vote. The person who opened it, or the owner, can cancel it before the close.
- The question, the choices, the ballots and the result are sealed. The operator sees that there is a vote, how many choices it has, who answered and when it ends.
- An even count can tie. The page says "tie", and the group decides.
- A member needs keys, as for each group (`GROUPS.md` §3).

## 11. Not in the first version

- **More places with one vote** (for example five representatives). The answer is the single transferable vote, ranked choice for more than one place. It becomes necessary if core chooses the representative form.
- **A vote of the whole community:** `COMMUNITY-VOTES.md`.
- **To give your vote to a different person,** votes with weight, votes with money.
- **More than half for some decisions,** for example two of three. It is one more number for votes with two choices. Core decides if and where it is necessary.
- **A vote with no handles.** If a group needs one later, a server that only removes the handles is not enough: an operator who is also a voter can put them back. Look first at blind signatures
  ([RFC 9474](https://www.rfc-editor.org/info/rfc9474)) and at Belenios (§7). In a small group, the numbers of §5.1 stay true.
- **A random draw after a tie,** and the seal with a set time (§7).

## 12. The parts of the build

Each part is one pull request, off until all of V-1 to V-4 are live. **V-2 to V-4 get a separate security review.**

| | Work | Done when |
|---|---|---|
| **V-1** | The count in `crates/core` (no IO, WebAssembly), the same count in `static/js/votes.mjs`, and one file with examples for both in `spec/` | Both give the same result for all 7,776 votes of 5 voters with 3 choices, and for random ones up to 10 choices. The two examples of §3.2 and the circle of §3.4 are in the file |
| **V-2** | Tables, the list of seats, the life of a vote, the odd rule, the reserve member, the pages with scripts off | Tests for each line of §2 and §4, and for each number of people from 1 to 14 with each number of answers. No route gives a ballot before the count starts, also not to an admin |
| **V-3** | Sign, seal, open, examine, count and compare in the browser. | A test server that changes, removes or adds a ballot, uses one from an earlier vote with the same question, uses an earlier one of the same voter, puts one below a different handle, or changes the question or the list: the page finds each one. For a false ballot that says "sent with scripts off", it shows that mark on the line. A voter who sends noise or a false result cannot stop the page |
| **V-4** | Signatures in `crates/pgp` (today it only verifies them), `n3x vote count`, "save the ballots", the export, the deletion after 90 days, the privacy page | The program gives the same result with no network |
| **V-4b** | Sensitive votes: the second question, the public text, the monthly line, the date | A test clock of 13 months: each sensitive vote is public one year after it opened at the latest, with each result of the second question, and also if it is canceled. No route shows the text, the real question or an open sensitive vote to the public or to an admin who is not a voter. The code of the line fits the text |
| **V-5** | Votes on boards and in shared folders. | A mark in the question and in a ballot never shows to an admin |
| **V-6** | Votes in the app, after W-10. New lines in the tables of `WEB-AND-APP.md`, and its line about events says "opinions", not "votes" | `scripts/web-and-app.mjs` passes |
| **V-7** | The quarterly vote | Before core has 13 seats |

If the browser gets its cryptography from Rust first (`BROWSER-WASM.md`), V-1 needs no second count in JavaScript.

**What waits for Nova's yes:** the deploy (new tables, new routes), the words of the privacy page, the first list of seats, and the first real vote.
The terms say now that "every decision is written down in public". Before V-4b is live, they must say that a sensitive one can wait for one year at most.

## 13. Questions for Nova

One at a time. The design uses the pick until there is an answer.

**Answered on 2026-12-30:**

- The voting members see who voted how, with handles (§5). It is the same for a vote about a member, so there is only one kind of vote.
- Results are public. A sensitive vote is public after one year at most, and the voters choose when (§5.3).
- Some votes belong to the whole community. `COMMUNITY-VOTES.md` §9 has the questions about these.

**Open:**

1. **A vote about a member:** the public gets only the decision and the type of reason (§5.3). Pick: yes.
2. **The lines with (open) in §4:** the newest person is the reserve member; before the first quarterly vote, the form is "direct"; below 13 seats, the last form stays. Also the reserve members see the ballots.
