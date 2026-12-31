# The swarm node: a computer that helps n3xu5 (design, 2026-12-30)

**Nova, 2026-12-30:** *"A node can choose to contribute whatever it's capable of, all the way up to full system control (e.g. leftover laptop
volunteered by owner may have windows or mac and perpetual proprietary software we can timeshare), to contribute bandwidth, sharded storage, proxy
throughput, compute, etc, to n3xu5 swarm. This should be an entirely voluntary process with no consequences for opting out at any time. Later when we
formalize the co-op there should be some kind of metered repayment system."* Then: *"Bandwidth first"*. Then: *"A volunteered full control machine
should attempt to be as operator blind as any other n3xu5 feature"*. Then: *"Build it as an optional feature of all n3xu5 native products. Default to
installing plain n3xu5 without swarm capability and treat swarm as a DLC, unless a user specifically opts for the package/installer version that already
includes swarm functionality"*. Then: *"Always able to moderate the main federated swarm"*.

**Status:** Nova said to build the first small version (2026-12-30). The node and the meeting point are built. They are off and not published. §13 has the parts. §16 says how swarm is an add-on. §12 has the questions for a lawyer. §13 says for each level what holds it back.

**Words.** The **owner** is the person whose computer helps. The **operator** is a person who runs n3xu5's server. A **node** is the program
that helps. It is a part of the **swarm add-on**, not of the app. A **member** is a person whose files, traffic or work the node helps with.

## 1. The answer in short

1. **Swarm is an add-on.** The normal n3xu5 app has no swarm code. A person adds swarm, or chooses the download that includes it (§16). Also then, it is off until
   the owner turns it on. Each thing has its own switch and its own limits. The website has no node.
2. **The first thing is bandwidth, for our own signed files.** A bad node cannot change them. No data of a member is in the files, but the owner sees the address of each person who gets one.
3. **The second thing is a direct path between members' devices**, and a sealed relay when there is no direct path. This takes real traffic off our server.
4. **A node never sends traffic to the open internet for another person.** That traffic looks as if it comes from the owner's home.
5. **One button stops all and removes all.** Nobody asks why, and the account does not show it. Our server or B2 has the first copy of all data, thus nobody loses data.
6. **A spare computer is erased first and starts our own system.** No person can log in to it: not the operator, and not the owner. Thus each of the
   two sees as little of the other as possible.
7. **Private work goes only to the computer of a person that the member trusts and names,** with a warning before each job (Nova, 2026-12-30). The owner can read it, and no laptop prevents that. The server never chooses
   a node for private work (§8.5).
8. **To share one licensed program with many people is mostly not permitted.** Some other uses are (§9).

## 2. What bandwidth is worth

This is important for the order of the work and for the promises that we make.

| | Our cost now | What the owner can pay |
|---|---|---|
| **Traffic** | [€2 for each TB](https://servers.guru/faq/) above the 5 or 20 TB of our plan (`TRAFFIC-NOTE.md` §3) | On an old Xfinity plan, [$10 for each 50 GB](https://www.xfinity.com/support/articles/data-usage-plan) above 1.2 TB, to a maximum of $100 each month. Uploads count |
| **Storage** | $6.95 for each TB each month, for one copy (`STORAGE.md` §7) | A part of a disk |
| **Tests on real computers** | We do not have them | Some hours |

- A node that gives 500 GB in a month saves us approximately **€1**, and only if we use more than our plan includes. A later repayment for bandwidth would be very small.
- Our own files are small. An update is 6 to 8 MB. Five TB is more than 600,000 updates. We do not need help with these today.
- **Watch is the one large user:** 4.5 GB in and 4.5 GB out for each hour of film (`MEDIA-LINKS.md` §1). A direct path removes this traffic. It needs its own protection first (§13).
- The true value of the first step is different. We learn to operate a swarm with data that nobody can damage and that is public.
- Storage and real computers are worth more than bandwidth. They come later because a fault there does more damage.

## 3. What we take from other networks

| Network | What we take | What we do not take |
|---|---|---|
| [Windows updates between computers](https://learn.microsoft.com/en-us/windows/deployment/do/delivery-optimization-workflow) | A list with the hash of each piece comes from a trusted source. A piece with a different hash goes away. The server is always there as the other source | On or off without a question |
| [Tor](https://community.torproject.org/relay/types-of-relays) | Relays that do not touch the open internet have few complaints. Tor and [EFF](https://www.eff.org/pages/legal-faq-tor-relay-operators) say: no exit at home | A public list of all nodes. Some banks and film services block the addresses in it, also for the owner |
| [Syncthing relays](https://docs.syncthing.net/users/relaying) | A relay carries only sealed data. Devices change to a direct path when they can. The relay sees addresses and sizes | An open pool where each relay helps strangers from the first start |
| [Storj](https://storj.dev/learn/concepts/file-repair) | Any 29 of 80 parts make the file again. Small random checks. Repair before too many parts are gone | A slow, orderly exit as a duty |
| [BOINC](https://arxiv.org/pdf/1903.01699) | Two unrelated computers do the same work, and we compare. Limits for time, processor, disk and network. [Programs signed with a key that is offline](https://github.com/BOINC/boinc/wiki/Code-signing) | Points and lists of the best helpers. They make it hard to stop |
| [IPFS](https://docs.ipfs.tech/concepts/privacy-and-encryption) | A file has its hash as its name | A public table that shows who has what |
| Networks that sell home connections | A warning. [Google wrote in July 2026](https://cloud.google.com/blog/topics/threat-intelligence/google-continued-disruption-residential-proxy-networks) that attackers use them, that the owner's address gets the blame, and that attackers can reach other devices in the home | All of it. Our words must never sound like "money for your unused internet" |

**The transport of the first version is QUIC (RFC 9000) with TLS 1.3,** through the library `quinn`. A device has a new key as its name each time that it starts. Two devices find
a direct path through home routers with the help of our meeting point: it sees the public address of each, and tells the two of each other at the same moment. If they do not find a direct path, there is none, and
the app uses our server.

**Why not [iroh](https://iroh.computer/blog/v1) now, as the first text of this design said.** We read its version 1.7.0 on 2026-12-30. It is good for devices that trust each other. But when two devices connect, it gives all private addresses
of the home to the other side, and no setting stops this (`collect_local_addresses` in `src/socket.rs`; its filter is only for published addresses). It also needs a relay and brings more than 200 packages. A node for public files needs none of
this. We look at it again for level 2, where a sealed relay is the purpose.

**Not BitTorrent**, although version 2 is a good standard with SHA-256 pieces. A person with the name of a file can collect the addresses of all who
have it. Also, Xfinity's rules name public torrent seeds as not permitted (§11). **Not `iroh-blobs`** now: its
[own page](https://github.com/n0-computer/iroh-blobs) says that the present version is not of production quality.

## 4. The levels

| Level | What the computer gives | Where it runs | When |
|---|---|---|---|
| **1. Public files** | Sends signed files of n3xu5 | In the add-on | First |
| **2. Sealed relay** | Passes sealed traffic between two devices of members | In the add-on | Second |
| **3. Storage** | Keeps sealed parts of files | In the add-on | After §7 |
| **4. Small jobs** | Calculates on public input, or for a person that the owner chose (§8.5) | In the add-on, in a closed box (WebAssembly) | After level 3 |
| **5. A spare computer** | All of it | Our own system, on an erased computer | Last |

An owner can turn on each level without the others. "Proxy" in Nova's list is level 2. A way out to the open internet is not a level (§6).

**A node works through a VPN,** for example WireGuard. If the owner chose the VPN as the network of the node, the node uses only that. When the VPN stops, the node stops too, and does not change to the normal connection. So the
other side sees the address of the VPN and not of the home. A VPN does not change what the contract with the provider permits (§11).

**The limits of the owner, for each level.** Our start values are low, and the owner can raise each one to all that the computer has:

| Limit | Start value |
|---|---|
| Upload speed | 1 Mbit/s |
| Data each month | 10 GB |
| Disk | 1 GB |
| Battery | only with the power cable in |
| Network | only the networks that the owner chose, for example the one at home. A new network means off: at work, at school, in a hotel |
| Mobile connection | never, if the system marks it as mobile or metered. A phone hotspot often looks like normal Wi-Fi, and the app says so |
| Hours | all, or a daily time |

The operator has separate limits against abuse, as Nova decided on 2026-12-23. For the rest, only the hardware is the limit.

**What the owner always sees,** in words and without a chart that a screen reader cannot read:

> **This computer helps n3xu5.** Now: 0.6 Mbit/s, to 2 people. This month: 3.1 of 10 GB. Kept here: 92 MB of n3xu5's own files.
> [Stop, and remove everything]

- A node runs only when a n3xu5 app or the window of swarm is open. Nothing starts by itself for this. A later version can offer that as its own switch.
- A child's profile and an unfinished account cannot have a node. For other members under 18, see §12.
- The website says in one line that there is an add-on for this.

## 5. How to leave

"Stop, and remove everything" does this at once, also without internet:

1. It ends all connections.
2. It deletes the kept data, the key of the node and the counts. One number stays on the computer until the month ends: the data that went in and out. Without it, off and on again would start the monthly limit at zero. To remove the add-on deletes this number too (§16).
3. It turns all switches off. The app does not ask why, does not ask again, and does not show a reminder.

A person can also close the app, pull the plug or remove the add-on. These are correct ways to leave. For levels 1 and 2, the meeting point forgets a node when its connection ends, or 30 seconds after its last sign.
For storage (§7), the database must keep the random key of the node, its parts and the day of its last sign until 7 days after it leaves. Backups keep this longer.

**No consequences** means these rules, and each gets a test:

- The account has no mark that says "had a node". An admin page cannot show it. `tests/operator_blind.rs` gets a plant for this.
- No function of n3xu5 depends on a node, and none becomes better with one. A download does not go faster for an owner.
- There are no points, no days in a row, no list of names and no thank-you that stops.
- Nobody loses data, because the server or B2 has the first copy (§7).

## 6. What each person can see

There are two operators here: the admin of n3xu5, and the owner of the computer. "At best" means that all works as designed. The last column says what no design hides.

| Work | The admin of n3xu5 sees | The owner of the node sees | How | What stays visible |
|---|---|---|---|---|
| **Public files** | That a node with a random key is on, and its address, in memory, while the node is connected. We do not ask or store whose it is | Which public file goes to which address, and when | The node's key is new at each start and is not connected to the account. The request to the meeting point has the pass that is the same for all members (`PODCASTS.md` §8), not the sign-in | The two addresses see each other. The owner learns that a person at this address uses n3xu5, and which version. An admin who changes the server can find whose node it is, because the owner signs in from the same address |
| **Direct path** | That two devices look for each other, and their addresses, in memory | Not a node of a third person. The two sides see each other's address, the times and the sizes | End-to-end encryption between the two. Both say yes first | Where the other person is connected |
| **Sealed relay** | That two devices look for each other, in memory. Not what they send | Two addresses, the times and the sizes. Not the content, and no names | The two devices have their own end-to-end encryption inside the relay | That these two addresses talk. In a small group, the owner can guess who |
| **Storage** | As today: owner, size and time of a file. New, also on the disk and in backups: which node has which part, and which nodes belong together | Random names, sealed parts of one size, and when somebody asks | The member's app seals the file. The server seals it again with a new key for each file (`STORAGE.md` §4), and then cuts it | How much the node keeps. A bad owner can keep a deleted part. Its key is gone from the server at once, and from our backups when the last one ends |
| **Small jobs** | The job, its result, and which node did it | **Everything in the job** | The server gives out only jobs with public input, so there is nothing to hide | — |
| **Private work for a trusted person** (§8.5) | That two devices look for each other, in memory. Not the job, and not who trusts whom | **Everything in the job** | The job is sealed from the member's device to the computer of the person that they named | The owner can keep a copy. No design prevents this |
| **A spare computer** | Which jobs it does, and the public address of the home. Not the old disk, not the devices in the home, not a screen | In normal use: nothing, because there is no login. **With tools: everything that a job has in memory** | §8 | §8 |
| **Remote use of a program** | Who asked for which computer | **Everything:** the screen, the files, the keys that a person types | Nothing hides this. The owner's system shows the screen | Thus only public work, and only as §9 permits. §8.5 is for jobs, not for this |

**No exit to the open internet.** If a node opened websites for others, the owner's address would be in the logs of those websites. Police and copyright owners
would write to the owner. A person who wants to help with that can run Tor's [Snowflake](https://support.torproject.org/anti-censorship/running-snowflake/): it connects people to Tor and is
not an exit. We do not make our own.

**Addresses of homes.** An address shows the provider and the approximate place. A public file that comes from a node shows the downloader's address to the owner, and the owner's to the downloader. So this needs a yes
from **both** sides. A computer gets files from nodes only if swarm is installed and its user turned on "Also get n3xu5's files from other members". Without it, the
app uses our server. The normal app cannot get files from nodes at all.

**What no design here fixes.** We make the app and sign it. A bad app from us could show or send all. Public source, builds with a proof and other people who build
the same file make this harder (`FEDERATION-TRUST.md`), not impossible. The same is true for the system of §8.

## 7. Storage

**The parts on the nodes are never the plan for the only copy.** B2 keeps the first copy. The swarm can become the *second* copy, which Nova wants "as soon as financially viable"
(`STORAGE.md` §6.1). For 2 TB, a second copy at B2 costs approximately $14 each month.

**How many parts.** We cut each sealed piece of 64 MB so that any 10 of 30 parts make it again (Reed-Solomon). This uses three times the space. We calculated the chance that a piece is lost if
a share of the nodes leaves before a repair. The nodes leave independently in this calculation:

| Way | Space | 10% leave | 20% | 30% | 50% |
|---|---|---|---|---|---|
| 3 full copies | 3.0 | 1 in 1,000 | 1 in 125 | 1 in 37 | 1 in 8 |
| any 10 of 20 parts | 2.0 | 1 in 1.4 million | 1 in 1,800 | 1 in 60 | 2 in 5 |
| **any 10 of 30 parts** | 3.0 | less than 1 in 10¹⁴ | 1 in 220 million | 1 in 140,000 | 1 in 47 |

2 TB is approximately 32,000 pieces. With 10 of 30 and 30% gone, the chance to lose at least one piece is 21%. With half gone, it is almost certain. True life is worse, because
many nodes leave together: one power cut, one provider, one bad update. **This is why B2 keeps the first copy.** If B2 is
lost, the parts are the only copy, and the server must make the files again from them at once, to a new place. A bucket at a different company (`STORAGE.md` §6.1) protects better
and costs money. The swarm costs less and protects less.

- **Placement:** one part for each owner, and one for each home network. For this, each owner has one random *owner number* from level 3 on (§10). The server sees which nodes belong together, but not to whom.
  A person with 10 accounts can still get 10 parts. They then have sealed data that they cannot open.
- **When it can start:** at 60 owners who are on most days, with sufficient disk. For 2 TB, this is 100 GB from each. With the start values of §4, 60 owners hold only 20 GB of files. Before that, we use a second bucket or nothing.
- **The app must run without its window for this,** because a node that is on for one hour each day fails too many checks.
- **Small files are an open question.** Most files are smaller than 64 MB, and parts must all have one size. They need a way to go together in one piece.
- **Checks:** the server asks for a random small block and its proof in a SHA-256 tree, as in BitTorrent v2. It keeps only the root. So it finds a node that threw the data away.
- **Repair:** a node that is silent for 7 days counts as gone. Below 20 parts, the server makes new ones from B2. If many nodes leave in one day, it repairs the pieces with the fewest parts first. Reads go to B2 at all times.
- **Traffic:** 2 TB makes 6 TB of parts, and all of it goes out through our server one time. That is more than the smallest plan includes, so it goes slowly.
- **Deletes:** the key goes from the server at once, as today. Then the server asks the nodes to delete. A node that is off deletes later. A bad node can keep its part. To read it, a person needs 10 parts and an old backup with the key, and then
  finds the member's own encryption. How long our backups stay is not written down today (`OPERATOR-BLIND.md` §1). We must decide it before level 3.
- **Illegal content:** the owner cannot open a part. The operator can delete a file by its number, as today. What the law asks of an owner is a question for the lawyer.

## 8. A spare computer with full control

"Full control" here means that the computer has only our system. It does **not** mean that a person at n3xu5 can operate it.

### 8.1 Before it joins: protect the owner

**First only PCs.** Macs with Apple's own processors cannot start from a USB stick in this way, and Linux on them needs a part of macOS on the disk. Intel Macs need a check.

The owner starts our installer from a USB stick. **All of this occurs before the computer talks to n3xu5 the first time:**

1. The installer says what will go away, and asks the owner to type the name of the disk. It never offers "keep Windows beside it".
   It says that the computer must be the owner's own, not one of an employer, a school or another person in the home.
2. It says: save your files, unplug all other disks, sign out of the Apple, Microsoft or Google account on this computer, and write down the license of the system.
3. It erases the full disk with the command of the disk itself, as the standard IEEE 2883 describes. [NIST SP 800-88 Rev. 2](https://csrc.nist.gov/pubs/sp/800/88/r2/final) is the guide for this.
   To write zeros over an SSD is not sufficient. Then the installer examines the result. If the disk cannot do this, the installer stops and tells the owner to use a different disk.
4. It installs our system. n3xu5 gets the size of the disk, the memory, the kind of processor, and nothing else: no serial number and no name.

An old battery that charges all day can be dangerous. The installer says: if the battery is swollen or gets hot, do not use this computer. At 15 watts, a laptop uses
approximately 11 kWh each month, and the owner pays for it.

### 8.2 While it helps: nobody logs in

- **There is no remote login, no remote screen and no password.** An admin of n3xu5 cannot look around. The computer accepts two things only: a new system
  that is signed with a key that is offline, and a job that is signed. The keys work as for the packages (`PACKAGES.md` §4).
- **Each job has its own small virtual computer** that goes away after the job. It has no network. If a job needs a file, the system brings it before the start.
- **The home network is closed to it.** The system refuses each private, local and group address, each address in the range of its own network (with IPv6, the devices in a home often have public addresses), and the public address of the home. It uses the router
  only to reach the internet and to get an address, and never opens its settings page. This does not help if somebody breaks the system itself. So the
  installer recommends a cable to a guest network, and says how to make one. It never sends the name of the Wi-Fi or the address of the router to n3xu5.
- **The disk for jobs has a new key at each start, and the key is only in memory.** If the owner pulls the plug, or takes the disk out, there is nothing of a job to read.
  Only sealed parts and the key of the node stay on the disk.
- The screen shows what the computer does now, in one sentence, and how to take it back.

### 8.3 What the owner can still read

**An owner with time and tools can read everything that a job has in memory.** They can change the system before it starts, or freeze the memory and read it in a different computer. We looked for a way
to prevent this:

- **AMD SEV-SNP** and **Intel TDX** encrypt the memory of a virtual computer. SEV-SNP is in AMD's [EPYC server processors](https://amd.com/en/developer/sev.html) from the 7003 on. TDX is in
  Intel's [Xeon server processors](https://www.intel.com/content/www/us/en/support/articles/000091103/processors.html) from the 4th generation on. **An old laptop has neither.**
- They also do not stop a person who has the computer in their hands. In 2025, researchers put a small device beside the memory and
  [read data from the two](https://www.schneier.com/blog/archives/2025/11/new-attacks-against-secure-enclaves.html). AMD says that physical attacks are
  [out of scope for SEV-SNP](https://www.amd.com/en/resources/product-security/bulletin/amd-sb-3040.html).
- **The security chip (TPM)** can tell us which system started. A person with the computer in their hands can deceive it, and it gives the computer a name for life. We do not use it as a proof.

**n3xu5 has the same limit in the other direction.** A bad system from us can see all that the computer sees. So each system is public before it starts, other people can build and compare it, and a computer installs it some days later.

So the machine is blind against a curious owner, a thief and a later buyer. It is not blind against an owner who wants to look. We say that, and we choose the work for it:

| Work | On a spare computer of another person |
|---|---|
| Send public files, pass sealed traffic, keep sealed parts | Yes. It never has the keys |
| Jobs with public input | Yes. Two computers of different owners do the job, and we compare. If they differ, a third one does it |
| Jobs that make something that people install | No. Our releases stay on GitHub's machines. A node can **build the same release again and compare** (`FEDERATION-TRUST.md` §2.2), and this makes our releases safer |
| Private work of a member | Only on the computer of a person that the member trusts and names (§8.5). The server never sends it to a node that the server chose |

### 8.4 How the owner takes it back

- **"Give this computer back"** on its own screen destroys the keys and turns it off. No password, no wait, no internet necessary.
- The power button always works. To pull the plug does no damage to n3xu5.
- Our installer never sets a password in the firmware, never locks the disk to us and never connects the computer to an account. Any USB stick can install a different system.

### 8.5 Private work on the computer of a trusted person

**Nova, 2026-12-30:** *"Yes, with a warning"*, on the question if members can run private work on a trusted person's computer. It works with level 4 and level 5.

1. **Both say yes, one time.** The owner chooses a member who may send jobs. The member accepts, and chooses the owner by name. The two compare a short number, in person or by voice, as for a Sneakernet contact (`SNEAKERNET.md` §5.3). So our server
   cannot put a different computer in its place. Each of the two can end this at any time, and the other person's app then says only "not available".
2. **The warning comes before each job.** It has no "do not show this again":

   > This work runs on a computer that belongs to another person: **sam**. Sam can read everything in it, and can keep a copy. n3xu5 cannot prevent that.
   > It sends: *budget.ods*, 40 KB.
   > [Cancel] [Run it on sam's computer]

   "Cancel" has the focus, and a screen reader reads the full text first.
3. **Only the member's own data.** The app refuses a file that another person shared with the member, a file of a group, mail from other people, and a calendar of other people, because those persons did not agree. It also refuses keys, recovery phrases, passwords and
   sign-in files that it knows. It cannot find a password that somebody wrote inside a normal file, or a file of another person that the member saved as their own. The warning is the only protection there.
4. **The server never chooses.** If sam's computer is off, the job waits or the member cancels it. It never goes to a different node.
5. **The job is sealed to sam's computer.** n3xu5 sees that two devices look for each other, in memory. It does not see the job. The two see each other's address. The list of trusted persons is only on the two devices, and is not a part of the account.
6. **Sam is protected too.** The job runs in the same closed box as each other job: no network, no files of sam, and sam's own limits. Sam can stop it at any time. After the job, the app deletes the input and the result. It cannot prove this to the member.

**Decided against:** to say yes one time for all jobs. A person forgets such a yes, and then a private file goes away without a thought.

## 9. Programs that the owner bought

We want to be "above board legally at all times" (Nova, 2026-12-24). We read extracts of the present terms on 2026-12-30. This is not legal advice.

| Program | What the terms say | Members use it from far away, in turns |
|---|---|---|
| **[macOS 27](https://www.apple.com/legal/sla/docs/macOS27.pdf)** (Tahoe has the same sections) | 2I: no use "in connection with service bureau, time-sharing, terminal sharing or other similar types of services", also inside one organization. 2J: one user at a time; no rent, lease or lending, except section 3 | **No** |
| **[Windows 11](https://microsoft.com/en-us/UseTerms/OEM/Windows/11/UseTerms_OEM_Windows_11_English.htm)**, the version that comes with a computer | 2(c)(v): not "to operate the device as a server", and not installed "for use only by remote users". 2(d)(v): one named user from far away. Others need their own license | **No** |
| **[Office 2024](https://microsoft.com/content/dam/microsoft/usetm/documents/office/2024-word/retail-(packaged)/Microsoft%20License%20Terms%20Office%202024%20-%20English.pdf)**, bought one time | One person at a time. No rent, lease or lending. Others from far away need their own license of the same edition | **No** |
| **[Ableton Live](https://www.ableton.com/en/eula/)**, bought one time | 6(1): "You may not rent, lease, or sublicense". Section 3: the network must be your own | **No**, as we read it |
| **[Adobe](https://www.adobe.com/africa/legal/terms-linkfree.html)**, a subscription | 3.1: one person, not shared. 6.4: not "on a time-sharing basis" and not "on behalf of any third party" | **No** |

**What is permitted, or probably permitted:**

1. **Tests of our apps on real computers.** This is the most useful one. GitHub gives us clean Macs and Windows computers, but not old ones, real screens, real graphics or a real screen reader.
   The owner starts our public test in the app, on their own computer, with their own license, and reads the result before it goes to us. The owner is the user, so no license moves.
2. **A Mac as a build and test machine for a developer.** Section 3A of Apple's license permits a lease only for "continuous integration services": to build software, to test it automatically, and tools for this. Each lease is 24 hours or longer.
   The other person has "sole and exclusive use and control" and accepts Apple's license. Apple gets a notice before. **For the lawyer:** who signs such a lease when n3xu5 is not registered.
3. **Free programs,** such as Blender, Krita, GIMP, Kdenlive, Ardour and LibreOffice. Their licenses permit each use, also from far away. They can be on each spare computer.
4. **The owner does the work.** A member asks, and the owner opens the file in their own program, at their own computer. This is one person who uses one license. The owner sees the file. Some licenses forbid paid work.
5. **Give the computer to a room,** for example a library or a workshop, where people sit at it one after the other. Windows is "for use by one person at a time" and its license can move with the computer.

A spare computer with our own system (§8) has no Windows or macOS any more, so these terms do not touch it. That is one more reason to erase it.
Levels 1 to 4 run on the owner's Windows or macOS, and there the words about "a server" and "time-sharing" can touch them (§12).

## 10. Abuse

| Danger | What we do |
|---|---|
| **One person makes a thousand nodes** | Level 1: they can give nothing false, only be slow, so it changes little. From level 3, each account gets one owner number each year. The server signs it without seeing it (a blind signature, RFC 9474, as in [Privacy Pass](https://www.rfc-editor.org/rfc/rfc9576.html)). **The app of each member gets one by itself, at a random time, with a node or without.** If only owners asked, the request would be a mark on the account |
| **A node gives false data** | Each piece has a hash in a list that Nova's package key signed. A false piece goes away, and the app does not ask this node again |
| **A node is slow or stops** | The app gets pieces from our server at the same time. Each piece has a time limit, so a node that sends one byte at a time does not help an attacker |
| **A node gives an old list to hide an update** | The list has a number and an end date. The app never goes back to a lower number, and says so when the list is after its end date |
| **A node lies about what it gave** | It gets nothing for it. For later, see §11 |
| **Somebody collects the addresses of homes** | We cannot prevent this. The meeting point gives three nodes for each request, by chance, with a limit for each address. While there are few nodes, one request can show all of them. The pass is the same for all members, so a person with a copied pass can ask too, for two days at most. In the other direction, a bad owner collects the addresses of those who download. **Both read this before they say yes** |
| **An attack on the owner's home** | The node opens no port in the router and does not ask the router for one. It understands one request: "piece 7 of file X", with a number that the meeting point gave to the two sides for this one meeting. It runs as its own process with the fewest rights that the system gives. It reads one folder. Its parser gets tests with bad input. It never connects to an address in the home network (§8.2), also if the other side asks for it, and it never tells anybody the private addresses of the home |
| **Two jobs come from one owner, who gives the same false answer two times** | The owner number finds this for one account. It does not find a person with many accounts. So a result never goes into something that people install |
| **A node as a weapon against others** | QUIC sends little to an address that did not answer (RFC 9000 §8). The node connects only to addresses from our meeting point, and the meeting point gives only addresses that it saw itself |
| **Illegal content** | Level 1 has only our own files. Level 2 keeps nothing. Level 3: §7 |
| **Somebody steals the key that signs** | The app holds the two public keys of the packages (`PACKAGES.md` §4). A list that the spare key signed can name new keys, remove the old one, and start the number again. Without the last point, a thief could sign one list with a very high number, and the app would refuse all good lists |

### 10.1 Moderation: a rule for each level

**Nova, 2026-12-30:** *"Always able to moderate the main federated swarm."*

The **main swarm** is the one that uses n3xu5's signed list and n3xu5's meeting point. The rule for it is:

> **The operator can always do two things: remove data from the swarm, and refuse a computer. Each level says before its start how, and how long
> it takes at most. A test proves the time. A level that cannot obey this rule does not start.**

A node that obeys our program does what this table says. It must also obey when it cannot reach us: silence from our server ends the work.

| Level | Remove data | Refuse a computer | At the latest |
|---|---|---|---|
| **1. Public files** | Sign a new list without the file. Each node reads the list again before one hour ends, stops giving the file, and deletes it | Write the address, or a range of addresses, in the file `refuse` of the meeting point. The node gets no more visitors. `*` refuses all nodes | Data: 1 hour. Computer: 10 seconds. A node with no connection to our server gives nothing after 24 hours |
| **2. Sealed relay** | We cannot see the content, so we end the connection and not the content. A member who gets bad content reports it, as with a direct message | The permission for a relay ends after 10 minutes. The two devices and the relay need a new one from our server, and the server can say no to each of them | 10 minutes |
| **3. Storage** | The server deletes the key at once, so nobody can open the parts. Then it tells the nodes to delete | The server gives the node no more parts, does not read from it, and makes its parts again on other nodes (§7) | Data: at once for the key, and 7 days for the parts. Computer: 10 seconds |
| **4. Small jobs** | The server signs each job. It stops the job, and gives no new job of that kind | The server gives the node no more jobs, and does not use its answers of the last 7 days again before it examines them | 10 minutes. A node asks at that interval if its job is still good |
| **5. A spare computer** | As the levels that it does | As the levels that it does. The operator can also refuse one version of our own system | As the levels that it does |

**What the operator cannot do,** because it is not possible or because it is private:

- **Nobody can take back a copy.** A bad owner can change the program and keep a file. The others no longer find this node, because it is refused.
- **A refusal is for an address or for a node, and not for a person.** A node of level 1 has a new name at each start, and the server does not know whose it is. A person can return with a different address. From level 3 on, each owner has one owner number, and
  the operator refuses that.
- **The operator does not open sealed data to moderate it.** A report from a person who can read it is the way in, as in each other part of n3xu5.
- **Private work on the computer of a trusted person** (§8.5) is between two people. Each of the two can end it. The operator can refuse the two devices, and cannot see the job.
- **If somebody breaks into our server, the rule waits.** They can show the last signed list again, and hide the new one. They cannot add or change a file. Nova then turns off the meeting point, or the list ends at its date.
- **Another swarm.** Our programs are free, so another server can have a swarm with its own list and its own meeting point. It is not the main swarm. Its files and nodes never come into ours, because our apps believe only our keys.

**For level 1, this is built and tested.** A file that goes from the list goes from the nodes. A node with an old list gives nothing. A refused address must go, and gets no visitors
(`bins/n3xu5-swarm/tests/swarm.rs`, `bins/n3xu5-meet/tests/meet.rs`, `scripts/swarm-homes.sh`). If the file `refuse` is not there or has a mistake, the last good one counts. If there was no good one since the start, the meeting point refuses all. An empty file is good, and refuses nobody.

## 11. The owner's internet contract, and repayment

**The contract between the owner and their provider is the owner's responsibility** (Nova, 2026-12-30: *"a volunteer's contract with their ISP isn't our domain, it's their responsibility to know that and appropriately wireguard or disable swarm functions"*).
It does not hold back a release. Our duty is to say it clearly, before the switch goes on:

> Some home internet contracts forbid sharing like this, and a data limit can cost you money. Check your contract first. If another person pays for the internet, ask them too.

- This stands directly above the switch, for each level, and not behind a link. The switch is off at the start. The app does not ask the owner to confirm that they read their contract, and does not guess who the provider is.
- **Examples, for the help page:** [Xfinity](https://www.xfinity.com/policies/residential-acceptable-use-policy) does not permit "running public servers, proxies, or gateways" or "hosting public torrent seeds or heavy peer-to-peer (P2P) file-sharing servers", and can stop the
  service. [Spectrum](https://www.spectrum.com/policies/internet-use-policy) does not permit an owner to redistribute access.
- **A VPN** hides the address of the home from the other side, and that is a good reason to use one. It does not change what the contract permits, and the data still counts for a data limit. A VPN company has rules of its own. We never offer a VPN as a way to hide
  a use that the contract forbids.

**Repayment comes later** (the co-op, a lawyer, crypto only). We promise nothing now, not in the app and not in words. We only keep the way open:

- The app counts what the node gave, for each level and month, **only on the owner's computer.** There is no central list of people.
- **Two people can sign a false receipt together.** So "signed by both sides" is not a proof. Later, only work that n3xu5 itself ordered and examined can count: a storage check that passed, a job that two nodes agree on. n3xu5 signs that receipt.
- The owner keeps the receipts and shows them only if they want to. "Stop, and remove everything" asks one time if the owner wants to save them. Blind signatures (RFC 9474) can hide which work a receipt is for.
- The protocol has a version number, so receipts can come without a new network.
- **An honest amount follows the real price** (§2): almost nothing for bandwidth, a few dollars for each TB of storage.

## 12. For the lawyer

These are about n3xu5's own duties and about the terms of programs. The contract between an owner and their internet provider is not one of them (§11).

1. What are n3xu5's own duties when its members pass sealed traffic for each other: notices, illegal content, requests from police?
2. What are the duties of n3xu5 and of the owner when sealed parts of other people are on the owner's disk?
3. Do Windows' rule about "a server" and Apple's rule about "time-sharing" and similar services apply to an app that shares files or does small jobs, as many apps do?
4. Who can lease a Mac under section 3A while n3xu5 is not registered? Is a public test that the owner starts free of all this?
5. Does "on behalf of any third party" (Adobe) forbid that an owner opens a member's file?
6. Repayment: tax, the status of the owner, and rules about sending money.
7. The addresses of homes that a node and our meeting point see are personal data. What must n3xu5 say and do for them, and what must the owner do?
8. Can a person under 18 have a node?

## 13. The first small version: public files

**What a person gets:** the app says that a new version is there and gets it, on Windows, Mac and with the AppImage. Today a person must look for it. Each download is checked against a
signed list. Members who want to help can turn on a node, and it is a second source. Linux packages stay with apt, dnf and pacman.

| Part | Work | Done when |
|---|---|---|
| **S-1** | **The signed list** (`packaging/repo/list.sh`, `crates/release`). `publish.sh` writes a list with the name, size and SHA-256 of each file and of each piece of 1 MiB, with a number and an end date. It signs it with the package key, in the same step as today | In a test, the app refuses a changed file, piece, number or signature, says when a list is after its end date, and gets new keys after a stolen key. Nova has no extra step at a release. If there is no release for 180 days, Nova signs again, as for the packages |
| **S-2** | **The new version in the app** (`bins/n3xu5-app/src/fresh.rs`), from our server only. The app looks when it starts and one time each day. It says nothing when there is no connection | On a clean Windows and Mac: the app finds, checks and opens the new version. An older or changed list is refused |
| **S-3** | **The node,** off: the switch, the limits, the text before it, the stop button (§4, §5), in the add-on (§16) | Each limit holds in tests with a false clock: month, hours, battery, a new network, a restart. After "Stop", only the number of the month is on the disk. No request to the router, no packet to the home network |
| **S-4** | **The meeting point,** a small program of its own (`n3xu5-meet`), in memory only. n3xu5d only gives the pass | A test looks for a known address and node key in all output of the program. A record of all packets shows no host except ours and the other side, no request to a router, and no private address |
| **S-5** | **The two together:** the add-on gets pieces from up to 3 nodes and from our server | With bad nodes (false data, one byte at a time, silent, endless), the download is correct, and at most 5 seconds slower than without nodes. Through WireGuard: when the VPN stops, no packet goes out on the normal connection. Two real homes with different providers: with the testers |
| **S-6** | A separate review of S-3 to S-5, the packages and installers (§16), the words of the privacy page, a deploy day | Nova approves the words and says yes. The node goes to testers first, to find faults |

**The state on 2026-12-30:** S-1 and S-2 are merged. S-4, S-5 and the program of S-3 are built, with tests on Linux, Windows and Mac. The window of S-3, the packages and S-6 are not built.
Nothing of the swarm runs on our server, and nobody can install it.

**Why the meeting point is not in n3xu5d.** It reads packets from strangers on an open port. n3xu5d has the data of all members, so a fault in this reader must not be a fault in n3xu5d. The operator can also stop it without a stop of the website.

**Why "at most 5 seconds slower".** Our files are 8 to 20 MB, and our server sends one in some seconds. If the server and the nodes start together, the server sends almost all, and the nodes help with nothing.
So the add-on gives the nodes 5 seconds first. If no node answers, the server starts at once.

**The first version uses IPv4 only,** and only the computers whose router keeps one public port for all destinations, as most home routers do. Others use our server. We add IPv6 after the first tests.

**A computer that misses two changes of the keys** cannot read the list any more, because it knows neither of the two new keys. The app then says that the list has no good signature, and the person gets the new version from the website.

**What it does not do:** it does not help much when our server is down, because the meeting point is on that server. A second meeting point at a different host can repair that later.

**How we know if it is good:** after two months, we ask the testers what their own app shows: how much their node gave, and how much they got from nodes. The app sends us no numbers. If it helps nobody, we say so and stop.

**After it, in this order:**

1. **A direct path between the app and a member's own Jellyfin,** then the sealed relay inside a group, where people know each other.
   **Our server protects a Jellyfin today:** without it, a person who knows the number of a film gets it with no sign-in, and a child's limits do not hold (`MEDIA-LINKS.md` §3 and §11). So this protection must first run at the home end,
   in `n3xu5-link`. Without it, there is no direct path. The relay waits for §12, question 1. The path works only for a device with our app. A TV and a browser stay with our server.
2. **Tests on real computers** (§9.1), because we lack them and they need no swarm.
3. **Storage** when §7 permits it, **small jobs**, and **a spare computer** last. Each gets its own design and review.

**What still holds each level back.** The contract of an owner with their internet provider holds back none of them (§11).

| Work | A lawyer first? | What else |
|---|---|---|
| The signed list and the new version in the app (S-1, S-2) | No. There is no node in it | Nova publishes a release |
| **Level 1,** public files, for testers | No | S-3 to S-5, a deploy day |
| **Level 1,** for all members | Two short questions about n3xu5's own duties: the addresses of homes (7) and members under 18 (8) | The words of the privacy page |
| The direct path between a member's own devices, or to a Jellyfin | No | The protection at the home end (above) |
| **Level 2,** the sealed relay | Yes: 1, 7 and 8 | The direct path first |
| Tests that the owner starts on their own computer | No, because the owner uses their own license. A lease of a Mac: 4 | A page with the tests |
| **Level 3,** storage | Yes: 2, 7 and 8 | 60 owners with sufficient disk (§7) |
| **Level 4,** small jobs, also private work for a trusted person (§8.5) | Yes: 3 and 8. With a bought program: 5 | Its own design and review |
| **Level 5,** a spare computer | As the levels that it does. Our own system is on it, so 3 does not count | Its own design and review |
| Each repayment | Yes: 6 | The co-op |

Question 3 does not hold back level 1. Windows itself has the same function: it can [send its updates to other computers on the internet](https://support.microsoft.com/en-us/windows/delivery-optimization-in-windows-dbcaf188-0cf9-427a-b791-a7c5d740a48c).

## 14. The decisions

| # | Decision | Who | Why |
|---|---|---|---|
| 1 | A node is voluntary, off at first, and a person can leave with no consequences | Nova | — |
| 2 | Bandwidth is first | Nova | — |
| 3 | Swarm is an optional add-on of all native products. The normal install has none of it. The website is not a node | Nova (2026-12-30) | §16 |
| 4 | A spare computer must try to be operator-blind | Nova | §8: nobody logs in |
| 5 | The first bandwidth is our own signed files | Claude | A bad node cannot damage them (§2) |
| 6 | QUIC with `quinn` and our own meeting point, no relay. Not iroh in the first version | Claude | iroh tells the other side the private addresses of the home, and no setting stops it (§3) |
| 7 | No exit to the open internet | Claude | The owner gets the blame (§6) |
| 8 | Both sides must agree before two homes see each other's address | Claude | A person who only updates the app did not choose this (§6) |
| 9 | B2 keeps the first copy of each file | Claude | The calculation in §7 |
| 10 | A spare computer is always erased and has only our system | Claude | It protects the owner and avoids the licenses (§8, §9) |
| 11 | No shared use of bought programs from far away. Tests on the owner's own computer instead | Claude, from the terms | §9 |
| 12 | Counts stay on the owner's computer. No promise of money | Claude, with Nova's rules on money | §11 |
| 13 | Private work can go to the computer of a trusted person, with a warning | Nova (2026-12-30: "Yes, with a warning") | §8.5 |
| 14 | Only the member's own data goes there. No files of others, no keys, no passwords | Claude | The other persons did not agree (§8.5) |
| 15 | The contract with the internet provider is the owner's responsibility. We say it clearly before the switch | Nova | §11 |
| 16 | A node that uses a VPN stops when the VPN stops | Claude | If not, the address of the home shows without warning (§4) |
| 17 | The operator can always moderate the main swarm | Nova (2026-12-30) | A rule with a time for each level (§10.1) |

**Question for Nova,** not urgent. The design uses the first answer until Nova chooses.

1. **Who gets help from a node?** *Now: members only,* so that strangers do not see the addresses of owners. The other way: everybody who downloads n3xu5.

**Different from `N3X-LIBS.md`:** its §5 gives a node one lasting OpenPGP key, and its §6 lets a node send a signed description of itself. For levels 1 to 4 this file counts: a random key, and no description that another
person can recognize. The OpenPGP key stays for Sneakernet nodes and towers, which want to be known.

## 15. What we did not check

- A separate reviewer read this design on 2026-12-30 and found 25 points. All are corrected here or named as open.
- We read extracts of the licenses and contracts, not each word. A lawyer must read the originals.
- The node between two real homes. The tests use two false homes with routers on one computer.
- How many members want a node. Nobody was asked.
- Which plan our server has (`TRAFFIC-NOTE.md` §3).
- The calculation in §7 has no numbers from real nodes. We need our own measurements before level 3.

## 16. Swarm is an add-on

**What a person sees.** n3xu5 installs without swarm. A person who wants to help adds it, as with extra content for a game. Then the account menu of the app has one more line, "swarm". It opens
the window of swarm, with the text, the limits and the switches, all off. A person who knows this from the start chooses the download "with swarm".

### 16.1 The parts

| Part | What it is | Where |
|---|---|---|
| **The app** | Knows that add-ons exist. It has no swarm code, and CI proves it: no swarm package in its dependency tree, and no swarm word in its program | `bins/n3xu5-app` |
| **The node** | Its own process, with the fewest rights that the system gives. It has no window | `bins/n3xu5-swarm` |
| **The window** | The text, limits and switches | `bins/n3xu5-swarm-window` |
| **The meeting point** | On our server | `bins/n3xu5-meet` |

### 16.2 How an app and an add-on talk

This is small, so that each later n3xu5 app can use it. **An add-on is a folder with a file `addon.json` and its programs.**

```json
{"interface": 1, "id": "swarm", "name": "swarm", "version": "2027.1.6", "window": "n3xu5-swarm-window", "helper": "n3xu5-swarm"}
```

1. The app looks in one place, which has the same protection as the app itself (§16.3). It never downloads an add-on by itself, and never takes one from a folder of the user's documents.
2. The app adds one line to the account menu. A press starts `window`.
3. When a member unlocked the app, it starts `helper stay` and keeps its input open. When the app ends, also in a crash, the input closes and the helper ends. This is how "only when an app is open" operates, with no service and nothing that starts with the computer.
4. The app writes the member pass to that input, one line. **Each app asks for the pass each day, with an add-on or without one,** so the request tells our server nothing. The pass is the same for all members (`PODCASTS.md` §8).
5. For a new version, the app asks `helper get <name>`. The helper answers with a file, or with nothing. The app keeps the input of the helper open here too: when the app closes, the helper stops. The app makes its own copy and examines that one against the signed list, as always. If there is no file, it uses our server. So a bad add-on cannot give the app a bad file.

**One node for each user account of the computer.** Each app starts a helper, and a lock on one file lets only one of them be the node. If its app closes, the next one continues.

**Different versions.** `interface` is a number that changes only when points 1 to 5 change. If the app does not know the number, it does not start the add-on and says which of the two is too old. Two nodes also agree on a number (`n3xu5-pieces/1`) before
they talk, and the meeting point brings together only nodes with the same list. So the app, the add-on and the nodes can each have a different version.

### 16.3 To install and to remove it

| System | Add it | The download that includes it | Remove it |
|---|---|---|---|
| **apt, dnf, zypper, pacman** | the package `n3xu5-swarm`. It needs `n3xu5`. The package `n3xu5` does not name it, not even as a suggestion | the package `n3xu5-with-swarm`. It is empty, and needs the two | remove `n3xu5-swarm`. All is gone, for each user of the computer |
| **Windows** | its own installer, for this user only | an installer that installs the two | "n3xu5 swarm" in Settings, Apps. The app stays. All is gone |
| **Mac** | its own app in its own disk image. Drag it to Applications beside n3xu5, and open it one time, because the Mac asks about each app with no paid signature | a disk image with the two | press "Stop, and remove everything", then drag it to the trash. **A Mac runs nothing when an app goes to the trash,** so without the button, the kept public files stay in the Library folder |
| **AppImage** | **not possible.** An AppImage is one closed file | an AppImage with swarm in it | press "Stop, and remove everything", then delete the file |

- On Linux, the package keeps the data of the node in `/var/lib/n3xu5-swarm`, with one closed folder for each user. So the system can delete it all, and never touches a home folder.
- An update of a package keeps the choice of the owner and the data. Only a removal deletes them.
- To remove the app and keep `n3xu5-swarm` is not possible on Linux. On Windows and Mac, swarm without an app does nothing, unless its own window is open.

### 16.4 What holds the node

The node has two processes.

**The keeper** decides if the node can run. It knows the settings, the clock, the battery and the network. It asks the system for the address of our server, and sends nothing itself.

**The worker** talks to the network. It is in a closed box with a folder of its own, and reads no file of the
owner. The keeper reads nothing from that folder. The choices of the owner are in a different one, so a broken worker cannot change them.

If the network changes, the keeper ends the worker in approximately one second. If the power cable goes out, this takes 10 seconds at most. It starts a new one if the owner permits it.

| System | How |
|---|---|
| **Linux** | Landlock, a part of the kernel, so the kernel must be 5.19 or newer. The worker writes only its own folder. It reads only that and the folders of the system. A second filter (seccomp) has a short list of the calls to the system that it can make. It cannot start a program or a second process, change the rights of a file, or talk to the programs of the desktop |
| **Mac** | `sandbox-exec`. The worker writes only its own folder, reads nothing else in `/Users` and `/Volumes`, starts no program, and asks no other program for anything but the certificates of the system |
| **Windows** | "Low integrity", for the worker. It can change nothing of the owner. It can still read and start programs with the same low rights, so this is weaker than the other two. The worker is a second copy of the program, because Windows gives this label to a file |

**What no box stops:** a broken worker can use the network, also the home network. The worker itself never does that. If somebody breaks it, the box protects the files and the programs of the owner, and not the other devices at home.

**The connection.** The worker binds its sockets to the one connection that the owner chose. The network has the number of its router as its name, so a different network with the same name is a new network.
Windows and most Linux desktops say if a connection is metered. A Mac does not say it, so there the owner must know it: the node uses only the networks that the owner chose.

A VPN has no router with a number, so its name and our address in it count. The node then also runs when the VPN goes over a different Wi-Fi, for example in a hotel. The window says this.

If the system refuses this protection, the node does not start, and the window says so.
