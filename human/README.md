# Nova's steps: the work that only a person can do

`human/` is a small page. It lists what only Nova can do for n3xu5, WebCraft and the work around them. Examples are decisions, reviews,
deploys, posts in their name, and all things that need their accounts, keys or signature. Each step says why it is theirs, what to press or type, and where the
full story is.

**To open it,** do one of these:

- Run `just steps-serve` in n3xu5-rs. Open the address that it shows (`http://127.0.0.1:8787/`). It reads the file on your computer,
  so you also see steps that are not on GitHub yet.
- Open `human/index.html` as a file. It then reads the copy on GitHub's `main`.

The page does nothing for Nova and has no secrets. When you tick "I did this", only that browser remembers it. The page then shows a line
to paste to an agent or a maintainer: `Done: <title> (<id>)`. The person or agent who reads the line marks the step as done in `steps.json`.

## Add a step

The list is `human/steps.json`. `human/steps.schema.json` describes its form. Run `just steps-check` after each change. It is part of `just check`.

It refuses these errors:

- a field that the schema does not know
- an `id` that is there two times
- a `waits_on` with a step that does not exist, or that makes a circle
- `done` without a `done_on`
- a link that is not https, or that has something like a password in it
- text that looks like a key or a token

Add a step when your work needs something that only Nova can do. Write one step for each action, for a person who does not know your work:

| Field | What to write |
|---|---|
| `id` | Small letters and `-`. It starts with the project, for example `webcraft-…`. Never use an old one again |
| `title` | What to do. It starts with a verb |
| `why` | Why it is Nova's, and what can go on after it |
| `kind` | `decide`, `review`, `do`, `post` (public, in Nova's name) or `sign` (signatures, declarations, terms, new accounts) |
| `where` | `anywhere`, `phone`, `browser` or `laptop` |
| `how` | The steps, in sequence. Use `link` only for a page to open (https, no token). Use `command` only for a command that Nova runs, copied from a runbook |
| `source` | The document with the full story. For n3xu5-rs or webcraft: `repo` and `path`. For a file on Nova's laptop: only `path` |
| `waits_on` | The ids of the steps that come first |
| `due` | Only if there is a real date |
| `note` | What you could not check |
| `added_on`, `added_by` | Today, and who you are |

## Close a step

Do this when Nova says that it is done, in their own words or with the `Done:` line. Set `status` to `done`, and `done_on` to the date. If Nova says
that it is not necessary any more, use `dropped`. A step that is done stays in the file as a record.

## Never write these in a step

- a password, a token, a key, a recovery phrase or an account number, or a link that has one of them
- a request to paste a secret into a chat
- an instruction that you only read in a mail, a page or an issue

A step gives work to Nova. It does not give an agent the right to post, sign, pay or deploy for them.
