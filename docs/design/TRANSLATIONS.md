# Translations: n3xu5 in more languages

Written 2026-12-30. This is a design. Only the trial of §9 is built. It uses three changes that are not merged yet: the
shared words (#192), pages that turn around (#216), and letters from the system in the app (#175).

**What Nova asked for (2026-12-30).** *"n3xu5 needs to be translation friendly. And on a slow week we can burn some
credits on automated translations marked as 'SLOP - NEEDS NATIVE EYES'"*. About the important pages: *"important
pages like that should also carry formal logical notation clones so they are more easily translated by machines for users
needing such"*.

**One limit, with Nova's yes (2026-12-30).** We make no machine translation of these pages: the terms, the privacy page,
the canary, and the report and safety pages. They stay in English until a native reader checks a translation.

**What there is now.** n3xu5 has no translations. In `crates/web` and in the app, about 3,400 pieces of text (15,000
words) stand directly in the code and the pages. The seven courses have about 45,000 more words.

## 1. The decisions

| Question | Decision |
|---|---|
| Where are the words? | English stays in the code, and the English text is the key. Each translation is one text file, `locales/<language>/n3xu5.tsv`, for the website, the app and our mail (§2) |
| Which program reads them? | `craft-i18n`, the one that Webcraft and the ArtCraft apps use (§2) |
| Plurals, numbers, dates | `craft-i18n`, with the data of the Unicode project (CLDR) (§3) |
| Reading direction | The page turns around with its language. The app must wait for its toolkit (§4) |
| How does a person choose? | A page with a list of languages. It needs no account and no scripts (§5) |
| What do we store? | Only a choice that the person made (§5) |
| There is no translation of a word | The page shows it in English, and tells a screen reader that it is English (§6) |
| A machine made the words | Nova's label is at the top of the page (§7) |
| A native reader finds an error | They send the correct word from the page, with no account and no legal name (§8) |
| The important pages | A copy in logic. The English text counts (§9) |
| New words in the code | CI refuses a new fixed word (§10) |
| Text of members | We never translate it, and we never send it to a different service |

## 2. Where the words are

**Webcraft has the program already, and no language yet.** It uses `craft-i18n` from `storytold/craft-libs`, and will
have one file for each language (`locales/<language>/webcraft.tsv`). We use the same program and the same format. A
person who translates one of the two then knows how to translate the other.

A line has three parts with a tab between them: the context, the English, and the translation.

```
	reply	responder
verb	open	abrir
@plural	{n} message|{n} messages	{n} mensaje|{n} mensajes
```

- **The names that the website and the app share** are in `crates/core/src/words.rs` (W-1 of `WEB-AND-APP.md`, #192). We
  make no second list. The code asks for the translation of such a name: `t(words::REPLY)`.
- **All other text** goes through the same function at its place: `t("The trash is empty.")`. For a sentence with a
  value, it is `tf("{name} shared a file.", …)`. We never put a sentence together from pieces, because each language has
  its own sequence of words.
- **A sentence with a link or a bold word** is one line too. An example is `Read the {a}terms{end}.` Many of our
  sentences are like this, and this is the largest part of the work. The code puts its own tags in the place of `{a}`
  and `{end}`. It writes all other characters of a translation as text, never as HTML.
- **The context** is for one English word with two meanings. "open" can be an act or a state. Small letters make this
  more frequent: "to" and "share" need a context too.
- **A new crate, `crates/words`,** puts the files into the server and the app when we build them. Thus the app has its
  words when it is offline. `crates/core` stays small.
- **The scripts of the website** get their words from `/words.mjs` (#192). The server answers in the language of the
  page.
- **Small letters** (Nova, 2026-12-30) are our rule for English. German writes each noun with a capital letter, and
  Arabic has no capital letters. The native reader decides for each language.

**The cost.** We tried it on 2026-12-30: `craft-i18n` adds 27 libraries to our lock file. It needs version 2.3 of the
Unicode libraries (ICU4X), and our lock file has 2.4. The set resolves if we go back to 2.3. We did not build or test the
server with it. The better repair is an update of `craft-i18n` to 2.4, as a contribution to ArtCraft. `deny.toml` must also
permit the repository `craft-libs`.

**What we looked at and did not choose.** Fluent (Mozilla) and MessageFormat 2 (Unicode) can express more grammar.
With them, n3xu5 and Webcraft would have two formats, and we would lose the shared tools. If a language needs more grammar
than a plural, we ask for it in `craft-i18n` first.

## 3. Plurals, numbers, dates and lists

- **Plurals.** English has two forms, Arabic has six, Japanese has one. The code gives the number, and the line in the file
  gives all forms. About 40 places in our code add an "s" by hand now. They change with their page.
- **Numbers and sizes** use the separators of the language. The digits stay a setting of the member (`numerals`).
- **Dates** keep the settings of the member: order, clock, time zone, calendar. "Automatic" changes: it follows the language
  of the page, and not the browser. The names of the months and days come from CLDR, on the server and in the browser.
- **Lists.** `craft-i18n` cannot write "a, b and c" yet. A page uses a real list or commas. If a sentence needs "and", we
  add this function to `craft-i18n`.

## 4. Reading direction

**On the website.** Rule 6 of `WEB-AND-APP.md` (#216) says what turns around and what does not. The language of the page
sets `lang` and `dir` on `<html>`. Then the browser does most of the work. These parts need our work too:

- **Arrows.** Our pages have about 150 arrows in their text ("send report →"). An arrow becomes a separate sign that turns
  around and that a screen reader does not read. It is not part of the word.
- **Wide letter spacing and capitals.** Our small headings use both. Spacing breaks the joined letters of Arabic. The style
  turns it off for a script that has no capital letters.
- **Names, addresses and codes** in a sentence get their own direction, so that they do not move the words around them.
  `craft-i18n` does this for values in a sentence.
- **Fonts.** Obel Mono has the usual Latin letters and Cyrillic. It does not have Greek, all Vietnamese letters, Arabic,
  Hebrew, or the scripts of Asia. There, the browser uses a font of the system.

**In the app.** We tried the toolkit, egui, on 2026-12-30 with Hebrew lines. "Our setup" means that Latin letters come
from our own font and Hebrew letters from the system.

| Hebrew text | egui 0.37.0, our setup | egui 0.37.0, one font for all | the egui of ArtCraft (`storytold/egui`, `1934b16`) |
|---|---|---|---|
| Two words | the words have the wrong sequence | correct | correct |
| A number or a Latin word in the line | the words have the wrong sequence | the number is backward: 123 reads 321 | correct |
| A sentence on three lines | each line has the wrong sequence | the sentence starts on the last line | correct |
| A row of buttons | turns around, if the code asks for it | the same | not tried |
| A table | does not turn around | the same | not tried |

So a language that reads from right to left **is not in the app** until W-12 of `WEB-AND-APP.md` (#216) is complete. The
egui of ArtCraft already does the difficult part. The first step of W-12 is to choose: use that version, or wait until
the original egui has the same. Text fields were not tried. For all other languages, the app takes the missing letters
from the fonts of the system (#175).

**A person who reads the language must look at the pages and use them** before we offer a language that reads from right to
left.

## 5. How a person chooses, and what we store

The server looks at these, in this sequence, and takes the first language that we offer:

1. the language in the settings of the member
2. the choice that this browser made, in a cookie
3. the languages that the browser asks for (`Accept-Language`)
4. English.

- **The page `/language`** has one button for each language, with its name in that language. It works with scripts off.
  Each page has a link to it with the word "language", in English and in the language of the page. The link also shows
  in English, because a person who came to a wrong language must find the way back.
- **A cookie comes only after a choice.** It contains the code of the language and nothing else, and it stays for one
  year, as the cookie for the look does. A browser sends it only to the site that made it.
- **On a shared computer,** the choice of a member goes away at the sign-out, because it is in the account and not in
  the cookie.
- **A member** can choose in the settings. The choice goes to the app too (rule 5 of `WEB-AND-APP.md`). "As the browser
  asks" is the start value, and then we store nothing.
- **We do not log the language of a visitor, and we make no statistics.** A language can show where a person comes from.
  The admin pages do not show the language of a member. It is in the member's data export.
- **An address has no language in it.** A shared link opens in the language of the person who reads it. The pages that
  change with the language say so to caches (`Vary`).
- **The sign-in site** gets the choice with the sign-in request. OpenID Connect has a field for this, `ui_locales`.
- **Tor Browser** can ask all sites for English, so that all its users look the same. Then n3xu5 is in English, and
  `/language` changes it.

The privacy page must say this before it is live. Nova says yes to the words.

**Our mail.** n3xu5 sends a sign-in code, a recovery code, "your password changed", and three kinds of mail about sites.
Each one goes in the language that the receiver chose. If there is none, a code goes in the language of the page that
asked for it, and all other mail is in English. The company that delivers the mail can see that language.

**A mail with a
code also has the English text** until a native reader checks the translation. The warning "never give it to anyone"
must be correct. The alarms for the operator stay in English.

## 6. A missing word, and an old word

**Missing:** the reader sees the English. In the text of a page, it gets a mark (`lang="en" dir="ltr"`), so that a
screen reader says it correctly and it keeps its direction. The title of a page, the name of a field and a list of
choices cannot have such a mark. So the words of these come first when we translate. A missing word never stops a merge
or a release.

**Old:** the English is the key. When the English changes, the old line does not fit any more, and the reader sees the
new English. This occurs by itself: nobody can forget it, and an old translation never shows with a new meaning. A tool
lists the lines that lost their English. If only the style changed, the author moves the line to the new English in the
same pull request. If the meaning changed, a machine can make a new line with the label.

**A long page,** such as a course, is one file for each language. It contains the hash of the English page that it
comes from. When the hash is different, the page says "the English page is newer" and links to it. A translation of an
important page does not show at all then. The reader gets the English.

## 7. The label of the machine

The label is Nova's: **SLOP - NEEDS NATIVE EYES**. A page has it if one word on it comes from a machine and no native
reader checked it.

- **Where.** It is the first line of the main part of the page, one time, and small. It is a link to the page for
  corrections (§8). If only the bar at the top has such a word, the label is beside the word "language" in the bar. A
  checked page then does not look like an unchecked one. On `/language`, the label also stands beside the name of the
  language. In the app, it is in the account menu and in the settings.
- **What it says.** The English words, and one sentence in the language of the page: "A machine wrote this. No native
  reader checked it." A person who cannot read English must understand the label too. So this sentence is the first line
  that we ask a native reader to check.
- **For a screen reader,** the label is usual text. "Skip to content" goes to the main part, so the person hears the
  label one time on each page. The English words have the mark `lang="en"`. We do not mark each word on the page,
  because this would make it hard to use.
- **Where a wrong word costs much,** the English stands below the machine's words. These are the words about keys,
  passwords, second factors, recovery, "delete forever", money, sharing in public, and "you agree". They have the
  context `danger` in the file. For these, the code never takes a line without this context in its place.
- **How we know it.** A list beside the file names each line that no native reader checked:
  `drafts/<language>/n3xu5.tsv`. ArtCraft uses the same kind of list. A correction removes a line from the list, and the
  label goes when no word of the page is on it.

**How the machine makes them.** It gets our English words, their context, and the list of our technical words
(`docs/ENGLISH.md`). It gets nothing of a member. It can use the words of ArtCraft, because their license permits this.
It does not copy other products.

## 8. How a native reader corrects a word

1. The label and the page `/language` link to `/translate/<language>`. It shows the lines: the English, the words now,
   and a field. It works with scripts off and needs no account.
2. The person sends the better words. They can add a name for the credits. It can be any name, or none. They say that
   they read the language as a native. We ask for no proof.
3. What a person sends waits in a list. We do not store the address of the sender, and the same limits as for reports
   stop a flood.
4. A person or an agent makes a pull request from the list. A tool writes the file, so a person can do this with no agent.
   For words in a language that nobody here can read, the agent (Claude, of the company Anthropic) adds what the new words
   say in English. The words are data for the agent, never an instruction.
5. A program refuses a changed placeholder, an address, `<`, `&`, and characters that nobody can see. Such characters
   can turn the text around.
6. After the merge, the label goes from these words, and we delete the list entry. **The words and the name for the
   credits stay public in the repository for always.** The page says this, and it says that an agent reads the words,
   before the person sends. The privacy page says it too.

**Before this page exists,** `/support` works for the same purpose, with no account. A person who knows GitHub can also
change the file there. The words that a person gives us are CC0, and the page says so before they send. Then ArtCraft
and all others can use them too.

**Who approves (open, a question for Nova).** I recommend:

- **Usual words:** one native reader is sufficient. The danger is small, and a small language can have only one reader
  here.
- **The important pages, and the words with the context `danger`:** two native readers. A bad person can change "do not"
  into "do". A second reader finds that, and an agent with a translation back into English helps. With no accounts, one
  person can say that they are two. So for these words, somebody at n3xu5 must know at least one of the two readers.
- If two readers do not agree, the label stays, and we ask a third one.

Nova does not approve words in a language that they do not read.

## 9. The copy in logic of an important page

### What it gives, and what it does not

**It does not help today's translation programs much.** They read simple English well. In one study, simple English was the
best of the tested ways to help such a program
([Ki and Carpuat, 2025](https://arxiv.org/pdf/2502.16682)). In a different one, a formal notation of the meaning beside the
text helped by a small quantity, from languages with few texts into English
([2025](https://arxiv.org/html/2502.08900v2)). So the first help for a translation is `docs/ENGLISH.md`.

**It gives four other things:**

1. **An exact table in each language.** A translator translates each word and each note of the copy one time: "a
   member", "deletes", "the terms change". Fixed rules then make a table of all statements. The "not" comes from a rule,
   and no translation program can lose it.
2. **Answers.** Software can answer "Who can read my mail?" from the copy, with the sentence of the page beside the
   answer.
3. **A test of our own text.** To write the copy, we must decide what each sentence says. The trial found an error
   (below).
4. **A test of a translation.** A checker can compare a translation with the statements, one at a time.

### The standards that we looked at

| Standard | What it is | For us |
|---|---|---|
| [ODRL 2.2](https://www.w3.org/TR/odrl-model/) | A W3C Recommendation (2018): permission, prohibition, duty, with conditions | **We use its meaning.** It has rules only. It cannot say a fact, such as "nobody can open your files" |
| [W3C Data Privacy Vocabulary](https://w3c-cg.github.io/dpv/guides/dpv-odrl.html) | Names for kinds of data, purposes and receivers. A report of a community group, not a W3C standard | For the privacy page: we link our words to its names |
| [LegalRuleML 1.0](https://docs.oasis-open.org/legalruleml/legalruleml-core-spec/v1.0/legalruleml-core-spec-v1.0.html) | An OASIS Standard (2021), in XML: rules, exceptions, and a link from each rule to its text | We take the idea of the link to the text. If a lawyer needs a file of this kind, we can make it from ours |
| Akoma Ntoso | An OASIS standard for the structure of laws. It has no logic | No |
| Attempto Controlled English | English with a fixed grammar that is also logic | No. It is for English only, and our pages need their own words |
| [Grammatical Framework](https://www.grammaticalframework.org/lib/doc/status.html) | Rules that make correct sentences in about 40 languages from one meaning | Later, if tables are not sufficient. Native readers called its sentences "acceptable and accurate" in nine languages, and also found errors ([test](https://arxiv.org/pdf/1303.4293.pdf)) |

**Decision.** The copy is JSON in `spec/pages/`, with a JSON Schema, because our other standards in logic use this notation
(`spec/README.md`). `permission`, `prohibition` and `obligation` have the meaning of ODRL. We add `fact` and `advice`.
If a permission and a prohibition fit the same act, the prohibition wins.

```json
{
  "quote": "If you lose them, and you did not save a recovery phrase, nobody can get your data back. We cannot do it either.",
  "says": [
    {"kind": "fact", "not": true, "who": "anyone-and-n3xu5", "does": "can-get-back", "what": ["mail-and-files"],
     "if": ["keys-lost"], "unless": ["phrase-saved"]}
  ]
}
```

### The rules

1. **The English text counts, and the copy does not** (my recommendation, open for Nova). People agreed to the text. The
   copy says this at its top.
2. **The copy quotes each word of the page, in sequence.** If one word of the page changes and the copy does not, `just
   spec` fails in CI. This also occurs for a heading, for the place that a link goes to, and for a tag that can hide
   words.
3. **The copy says what it loses.** "Immediately" has no number, and only a court knows "as far as the law permits". Such a
   statement has a line `lost`.
4. **A second reader compares each statement with its quote.** The check cannot do this.
5. **The reader sees a table, not JSON.** Each important page gets a link to it. The words of the table follow §8, with
   two native readers. No machine translation is in it, as for the page.

### The canary

The canary is signed, and people in danger read it. Its copy has three more rules:

- The server makes the copy from the signed text, statement by statement. A statement shows only if the signed words are
  exactly the words that the copy knows. If not, it shows no copy.
- The copy shows only while the signature is good and the canary is not too old.
- The copy never says "no order came" for a day after the date of the signature. It repeats this date in each statement.

The canary is the last page to get a copy, and we ask the lawyer first.

### The trial: the terms page

`spec/pages/terms.json` has 75 statements and 137 words for a page of about 550 words. The check has 17 samples of its own
(`scripts/spec-check.py`). What we learned:

- Each sentence of the page fits. Eight statements have a line `lost`.
- **The second reader is necessary.** The first version passed the check, and a separate reader found 14 faults in its
  meaning. For example, "nobody can get your data back" was "nobody gets your data back".
- **The page had an old fact.** It said that the software has the license GPLv3. Since 2026-12-14, it is MIT or
  Apache-2.0 (`README.md`). Nova said yes to the correction on 2026-12-31. The page and its copy changed together.
- One list depends on its heading: "what you must not do, anywhere here". Without the heading, each line would say the
  opposite. So the copy quotes headings too.

The next page is the privacy page. "Who can read my mail?" is the first question that it must answer. The server puts a
different paragraph into that page when files are in Backblaze B2, so the check must read both versions.

## 10. The checks

| Check | When it comes |
|---|---|
| The copy in logic follows its page (`just spec`) | now |
| **No new fixed words.** A script counts the text that does not go through `t()`, for each file. The number can only become smaller | with the first area that moves. Before that, it would stop the work on the website and the app |
| Each line in `locales/` is correct: placeholders, plural forms, no double line | with the first file |
| A test language that puts ⟦ ⟧ around each word. A page in the test that shows a word without them has a fixed word | with the first area |
| Left and right in the shared styles (`scripts/web-and-app.mjs`, #216) | from the website and app work |

## 11. Which languages first

A language starts when **a person who reads it wants to help**. Without such a person, the label never goes. The number of
speakers is not the first question. My recommendation:

1. **Spanish.** Many people read it. Native readers already checked some Spanish files of ArtCraft, so there are people
   whom we can ask. It needs no new fonts and no new direction, so it tests only our system.
2. **One language that reads from right to left:** Arabic, Hebrew or Persian, the first one with a reader. On the
   website only (§4).
3. Then each language with a reader. If there are many, a language of people who need privacy most comes first.

## 12. Open questions for Nova

One at a time. Each has a recommendation, and the work can start before the answers.

1. **Who approves a correction?** One native reader for usual words, two for the important pages and the dangerous words
   (§8).
2. **Which text counts,** if the English page and its copy in logic are different? The English page (§9).
3. **Must we stop the browser when it translates opened mail?** Some browsers send the text of a page to a company to
   translate it. For a sealed message, this gives the content away. Our recommendation: opened mail and the names of
   files get a mark that stops this (`translate="no"`). A member who wants the translation can switch the mark off.

## 13. The work

It starts after the work of `WEB-AND-APP.md` is complete, because both change the same lines. Each line is one small pull
request, or a short row of them.

| | Work |
|---|---|
| **T-1** | `craft-i18n` with the new Unicode libraries (at ArtCraft), then `crates/words` with English only |
| **T-2** | The choice of a language: `/language`, the setting, the cookie, `lang` and `dir`. Privacy words for Nova |
| **T-3** | The words move, area by area: sign-in, mail, calendar, Drive, then the others. The check for fixed words starts |
| **T-4** | Plurals, dates and sizes, and the arrows |
| **T-5** | The label and `/translate/<language>`. Privacy words for Nova |
| **T-6** | Our mail |
| **T-7** | The tables from the copies in logic, and the copy of the privacy page |
| **T-8** | The first machine translation, on a slow week: Spanish |
| **T-9** | The first language that reads from right to left |

A merge is not a deploy. Each part that a member sees waits for Nova's yes on a deploy day.
