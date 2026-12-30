# How we write: simple English

**Nova, 2026-12-29:** *"Always communicate with me and write documents in ASD-STE100"*.

ASD-STE100 Simplified Technical English is a standard for technical text. It has rules for sentences, and a
dictionary of approved words. Each approved word has one meaning. People who read English as a second language
understand such text better. A translation of it, by a person or by a machine, has fewer errors.

This page tells how n3xu5 and WebCraft use the standard. The standard belongs to ASD, in Brussels, and has a
copyright. You can get it free of charge from [the site of its maintenance group](https://www.asd-ste100.org/). We do not
copy its text or its dictionary. The word lists below are our own. We try to obey the standard, but nobody
certified our text.

## Where the rules apply

They apply to all new text that a person reads: documents, pages, courses, help and pull requests. When you change an
old paragraph, write all of that paragraph in this way. [`DOCS.md`](DOCS.md) tells which old documents get new text, and when.

They do not apply to these texts, and nobody changes them for style:

- a quote of Nova or of another person
- a signed canary, a license, and a message that we sent
- text for other projects (`upstream/`), which has the style of that project
- commands, code, file names, and the words on a button as the program shows them
- records of a day: a deploy, an audit, a review, a past release

The terms, the privacy page, the canary, and the report and safety pages have one more rule. Nova says yes to the
exact new words before they change.

## The rules

1. An instruction has 20 words at most. A description has 25 words at most.
2. Write one instruction in one sentence. Start it with the verb: "Open the file."
3. If an instruction has a condition, write the condition first: "If the check fails, stop."
4. Write one subject in one paragraph. A paragraph has six sentences at most.
5. Use the active voice. Say who or what does the act.
6. Use simple verb forms: the simple present, the simple past, the simple future and the imperative.
7. Do not use the "-ing" form as a verb. Write "the server starts", not "the server is starting".
8. Use one word for one meaning. Use the same word each time, also when it is dull.
9. Write the full words: "do not", "it is". Keep "the", "a" and "that".
10. Do not put more than three nouns together. Write "the key of the backup server".
11. Do not use idioms, jokes that need a culture, or words with two meanings.
12. Use a list when a sentence has more than two items or conditions.
13. Do not use the semicolon. Write two sentences.
14. Write a warning before the step that it is about. Say what can go wrong.

Facts come before style. Before you keep an old sentence, make sure that it is still true. If it is not, remove it. A
shorter document is better than a complete one that nobody reads.

**How to count.** Each of these is one word:

- a number, a code span, an address or a quote
- a word with a hyphen
- the name of a control with its menu (File › Open…)

Text between parentheses is a sentence of its own. Each item of a list is also a sentence of its own.

## Words that we do not use

The check reads this table. Add a line when you find a word that causes a problem.

<!-- english: off -->
| Do not write | Write |
|---|---|
| via | through, or with |
| e.g. | for example |
| i.e. | that is |
| etc, and so on | the full list, or "and other …" |
| utilize, utilizes, leverage, leverages | use |
| ship, ships, shipped, shipping | release, or deploy |
| roll out, rolls out, rolled out | deploy |
| go live, goes live, went live | "is live", or deploy |
| log in, logs in, logged in, login, log on | sign in |
| log out, logs out, logged out, logout | sign out |
| spin up, fire up, kick off, kicks off | start |
| out of the box, under the hood, on the fly | say what occurs |
| a lot of, lots of, plenty of | many, or much |
| a couple of | two, or some |
| a bit of, a bunch of | some |
| in order to | to |
| prior to | before |
| as well as | and |
| get rid of, gets rid of | remove |
| figure out, work out | find, or calculate |
| look into | examine |
| ensure, ensures | make sure that |
| however | but |
| whilst | while |
| should | must, or "we recommend that" |
| may, might | can, or "it is possible that" |
| grab, grabs | get |
| pick, picks, picked | choose, or select |
| tweak, tweaks | change |
| kill, kills, killed | stop |
| nuke, blow away | delete |
| simply, easily, obviously, of course | nothing: remove the word |
| just | only, or remove the word |
| allows you to, lets you | you can |
| up to date | current |
| hopefully | nothing: say what you know |

<!-- english: on -->

## Our technical words

ASD-STE100 lets each project have its own technical nouns and verbs. These are ours. Use each one only with this
meaning.

| Word | Meaning |
|---|---|
| **member** | a person with an n3xu5 account |
| **handle** | the public name of a member. Not "username" |
| **sign in** (verb), **sign-in** (noun) | to open a session with an account |
| **password** | the secret that a member types to sign in |
| **passphrase** | the secret that opens the member's keys, when it is not the password |
| **recovery phrase** | the words that open the keys if the member forgets the password |
| **key** | a cryptographic key |
| **seal** (verb) | to encrypt for one receiver, so that no server on the way can read it |
| **operator** | the person who runs a server |
| **operator-blind** | the operator cannot read it |
| **server** | the program `n3xu5d`, and the computer that it runs on |
| **node** | a computer of a member that helps n3xu5 |
| **deploy** (verb and noun) | to put a new version on the live server |
| **release** (verb and noun) | to publish a version that people can download |
| **merge** (verb) | to put a change on `main`. It is not a deploy |
| **pull request** | a proposal to merge a change |
| **the gate** | `just check`: all checks that a change must pass |
| **window** | in a deploy document: the hour on Wednesday for the deploy. In an app: the area on the screen |
| **record** | a document that tells what occurred on a day. It does not change later |
| **site** | in WebCraft: all pages and flows of one `.webcraft` file |
| **element** | one item on a page: a heading, a picture, a button |
| **flow** | in WebCraft: steps that run when something occurs on the site |
| **canvas** | the area where WebCraft shows the page and you change it |
| **export** (verb and noun) | to write a site as files |

## The check

`scripts/english-check.py` finds some errors: long sentences and paragraphs, short forms, the words of the table above, the
semicolon, and some verb forms. It cannot tell if a text is clear or true. A person or a second agent reads for that.

```sh
just english                                  # the text that you changed since main
python3 -I scripts/english-check.py FILE      # all of one file
```

On GitHub, the check runs on each pull request of n3xu5-rs and WebCraft. It looks only at the paragraphs that the pull
request changes. It gives warnings, and it stops nothing. A warning can be wrong. If it is, leave the text as it is.

To keep the check away from a part that must have the wrong words, put `<!-- english: off -->` before that part and
`<!-- english: on -->` after it.
