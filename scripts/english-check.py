#!/usr/bin/env python3
"""The check of our text rules (docs/ENGLISH.md). It gives warnings and stops nothing.

    english-check.py FILE...                 all of each file
    english-check.py --since REF [FILE...]   only the text that changed after REF
    --github    GitHub annotations, and a table in the job summary
    --count     one line for each file: the number of warnings and of words
    --strict    exit 1 if there is a warning

The words that we do not use come from the first table of docs/ENGLISH.md, "Do not write | Write".

How it reads a file: it puts a mark in the place of code, addresses, tags and quotes, and keeps all
line ends. Thus the line numbers stay correct. A quote, a code span or an
address is one word. A quote is the text of another person, so no rule applies in it.
"""

import html
import os
import re
import subprocess
import sys
from pathlib import Path

RULES = Path(__file__).resolve().parent.parent / "docs/ENGLISH.md"
MAX_TEXT, MAX_STEP, MAX_PARAGRAPH = 25, 20, 6
GAP = "\0"  # no character here: padding, and marks that are not text
END = "\1"  # the end of a block

# Text of others, generated text and test data. docs/ENGLISH.md gives the reasons.
SKIP = re.compile(
    r"(^|/)(tests?|fixtures|0003-fixtures|golden|vendor|upstream|node_modules|target|reference|canary)/"
    r"|(^|/)(LICENSE[^/]*|ROUTES(-RS)?\.md|credits-rust\.html)$"
)
STEP_VERBS = set(
    """add answer apply ask attach build call change check choose clear click close come compare connect copy count
    create cut delete deploy disconnect do download draw drag drop edit enter examine export fill find follow get
    give go hold import install join keep leave let look make measure merge move name open paste point prepare press
    print publish push put read refer release remove rename repeat replace restart run save say scroll seal select
    send set show sign start stop tap tell test tick try turn type undo unpack update upload use wait watch write""".split()
)
IRREGULAR = (
    "been|begun|become|broken|brought|built|chosen|come|done|drawn|driven|fallen|found|given|gone|got|grown|"
    "held|kept|known|left|lost|made|meant|met|paid|put|read|said|seen|sent|set|shown|spent|stolen|taken|told|"
    "thought|understood|won|written"
)
CONTRACTION = re.compile(
    r"\b(\w+n['’]t|(?:i|you|we|they|he|she|it|that|there|who|what|this)['’](?:re|ll|ve|d|m)|"
    r"(?:it|that|there|here|what|who|where|how|let|he|she)['’]s)\b",
    re.I,
)
NOT_VERBS = r"(?!(?:nothing|something|anything|everything|string|thing|king|ring|spring|evening|morning)\b)"
PROGRESSIVE = re.compile(rf"\b(?:am|is|are|was|were|be|been)\s+(?:not\s+)?{NOT_VERBS}\w+ing\b", re.I)
PERFECT = re.compile(rf"\b(?:has|have|had)\s+(?:not\s+|never\s+|already\s+)?(?:\w{{2,}}ed|{IRREGULAR})\b", re.I)
PASSIVE = re.compile(rf"\b(?:is|are|was|were|be|been)\s+(?:\w+ly\s+)?(?:\w+ed|{IRREGULAR})\s+by\b", re.I)


def pad(match, mark="X"):
    """The mark, and then nothing for the rest of the match. Line ends stay."""
    text = match.group(0)
    return mark + re.sub(r"[^\n]", GAP, text[len(mark):]) if mark else re.sub(r"[^\n]", GAP, text)


def drop(match):
    return pad(match, "")


def quote(match):
    """One word, and the full stop if the quote has one: it can end our sentence too."""
    text = match.group(0)
    stop = text[-2] if text[-2] in ".!?" else GAP
    return pad(match)[:-2] + stop + GAP if len(text) > 3 else pad(match)


def end(match):
    return pad(match, END)


def quotes(text):
    # Not across an empty line or the end of a block: one lost quote mark must not hide a page.
    text = re.sub(r"“(?:(?!\n\s*\n)[^”\1])*”", quote, text)
    return re.sub(r'(?<![\w"])"(?=\S)(?:(?!\n\s*\n)[^"\1])*"', quote, text)


def markdown(text):
    text = re.sub(r"<!-- (craft-agents:start|english: off).*?(craft-agents:end|english: on) -->", drop, text, flags=re.S)
    text = re.sub(r"^([ \t>]*)(```+|~~~+)[^\n]*\n.*?(?:^[ \t>]*\2[^\n]*$|\Z)", end, text, flags=re.S | re.M)
    text = re.sub(r"<!--.*?-->", drop, text, flags=re.S)
    text = re.sub(r"(`+)(?!`)(?:(?!\n\s*\n).)+?(?<!`)\1(?!`)", pad, text, flags=re.S)
    text = re.sub(r"^\s*\[[^\]\n]+\]:\s.*$", end, text, flags=re.M)
    text = re.sub(r"\]\([^)\n]*\)", drop, text)
    text = re.sub(r"!?\[(?=[^\]])", drop, text)
    text = re.sub(r"<?https?://[^\s>)]+>?", pad, text)
    text = re.sub(r"</?[a-zA-Z][^>\n]*>", drop, text)
    out = []
    for line in text.split("\n"):
        line = re.sub(r"^[ \t>]*> ?", drop, line)
        if not line.strip(GAP + " \t"):
            line = END + line[1:] if line else END
        elif re.match(r"\s*#{1,6}\s", line):
            line = re.sub(r"^\s*#+", end, line) + END
        elif re.match(r"\s*\|", line):
            line = re.sub(r"[ \t]*\|", end, line)
            line = "".join(c if c not in "-:" else GAP for c in line) if not re.search(r"\w", line) else line
        elif re.match(r"\s*([-*_])\s*(\1\s*){2,}$|\s*=+\s*$", line):
            line = END * len(line)
        else:
            line = re.sub(r"^\s*(?:[-*+]|\d+[.)])\s", end, line)
        out.append(line)
    text = "\n".join(out)
    text = re.sub(r"\*+|(?<!\w)_+|_+(?!\w)", drop, text)
    return quotes(text)


def page(text):
    """HTML, with askama's marks."""
    text = re.sub(r"\{#.*?#\}|\{%.*?%\}|<!--.*?-->", drop, text, flags=re.S)
    text = re.sub(r"<(script|style|pre|svg|title)\b.*?</\1\s*>", end, text, flags=re.S | re.I)
    text = re.sub(r"\{\{.*?\}\}|<(code|kbd|samp|blockquote|q)\b.*?</\1\s*>", pad, text, flags=re.S | re.I)
    text = re.sub(r"</?(?:a|abbr|b|bdi|cite|em|i|mark|s|small|span|strong|sub|sup|time|u|wbr|br|img)\b[^>]*>", drop, text, flags=re.I)
    text = re.sub(r"<[!/a-zA-Z][^>]*>", end, text)
    text = re.sub(r"&#?\w+;", lambda m: pad(m, html.unescape(m.group(0))[:1]), text)
    text = re.sub(r"https?://[^\s<)]+", pad, text)
    return quotes(text)


def word_rules():
    rules = []
    for line in RULES.read_text(encoding="utf8").split("\n## Our technical words")[0].splitlines():
        cells = [c.strip() for c in line.strip().strip("|").split("|")]
        if not line.startswith("|") or len(cells) != 2 or cells[0].startswith(("-", "Do not write")):
            continue
        for words in cells[0].split(","):
            w = words.strip()
            form = re.escape(w).replace(r"\ ", r"\s+")
            # As written, or with a capital first letter: "SHOULD" (RFC 2119) and the month stay.
            if w != "may":
                form = f"[{w[0]}{w[0].upper()}]" + form[1:]
            rules.append((w, re.compile(rf"(?<![\w-]){form}(?![\w-])"), cells[1]))
    return rules


def count_words(sentence):
    # "File › Open…" is the name of one control: one word.
    sentence = re.sub(r"\S+(?:\s+›\s+\S+(?:\s+[A-Z]\S*)*)+", "X", sentence)
    return len(re.findall(r"[^\W_][\w'’./:@%+-]*", sentence))


def is_step(sentence):
    first = re.match(r"\W*([A-Za-z]+)", sentence)
    if not first:
        return False
    if first.group(1).lower() in ("if", "when", "before", "after", "then", "to") and "," in sentence:
        first = re.match(r"\W*([A-Za-z]+)", sentence.split(",", 1)[1]) or first
    return first.group(1).lower() in STEP_VERBS


def sentences(block):
    """Each sentence of a block, with its place. The text between parentheses is one of its own."""
    parts = [(0, block)]
    for m in re.finditer(r"\(([^()]*)\)", block):
        parts.append((m.start(1), m.group(1)))
    parts[0] = (0, re.sub(r"\([^()]*\)", lambda m: pad(m, ""), block))
    for at, text in parts:
        begin = 0
        for m in re.finditer(r"[.!?:][\0\"”)]*(?=[\s\0]+[\0]*[A-Z0-9“(])|[.!?][\0]*\s*$|$", text):
            if m.group(0)[:1] == ":" and not re.match(r"[\s\0]*[A-Z][a-z]", text[m.end():]):
                continue
            chunk = text[begin:m.end()]
            lead = len(chunk) - len(chunk.lstrip(" \t\n\0"))
            if chunk.strip(" \t\n\0"):
                yield at + begin + lead, chunk[lead:]
            begin = m.end()


def check(name, text, rules):
    """Yields (first line, last line, message)."""
    marked = page(text) if name.endswith((".html", ".htm")) else markdown(text)

    def line(at):
        return marked.count("\n", 0, at) + 1

    for m in re.finditer(rf"[^{END}]+", marked):
        block, start = m.group(0), m.start()
        said = 0
        for at, raw in sentences(block):
            plain = re.sub(r"\s+", " ", raw.replace(GAP, "")).strip()
            words = count_words(plain)
            said += words > 2
            first, last = line(start + at), line(start + at + len(raw.rstrip()))
            limit = MAX_STEP if is_step(plain) else MAX_TEXT
            if words > limit:
                kind = "an instruction" if limit == MAX_STEP else "a sentence"
                yield first, last, f"{words} words, and {kind} has {limit} at most: \"{plain[:70]}…\""
            found = [(c.group(0), "write the full words") for c in CONTRACTION.finditer(plain)]
            found += [(p.group(0), "use the simple present, past or future") for p in PROGRESSIVE.finditer(plain)]
            found += [(p.group(0), "use the simple past or present") for p in PERFECT.finditer(plain)]
            found += [(p.group(0), "say who does it first (active voice)") for p in PASSIVE.finditer(plain)]
            found += [(w.group(0), f"write: {to}") for _, form, to in rules for w in form.finditer(plain)]
            if ";" in plain:
                found.append((";", "write two sentences"))
            for what, to in dict.fromkeys(found):
                yield first, last, f"\"{what}\": {to}"
        if said > MAX_PARAGRAPH:
            body = block.strip(" \t\n\0")
            first = line(start + block.index(body))
            yield first, first + body.count("\n"), f"{said} sentences, and a paragraph has {MAX_PARAGRAPH} at most"


def git(*args):
    return subprocess.run(["git", "-c", "core.quotepath=off", *args], check=True, capture_output=True, text=True).stdout


def changed(since, only):
    """{file: set of new line numbers} for each text file that changed after `since`."""
    files, name = {}, None
    diff = git("diff", "-U0", "--no-color", "--no-ext-diff", "--diff-filter=AMR", since, "--", *(only or ["*.md", "*.html"]))
    for line in diff.splitlines():
        if line.startswith("+++ "):
            name = line[6:].rstrip("\t") if line.startswith("+++ b/") else None
        elif name and (m := re.match(r"@@ -\S+ \+(\d+)(?:,(\d+))? @@", line)):
            at, size = int(m.group(1)), int(m.group(2) or 1)
            files.setdefault(name, set()).update(range(at, at + size))
    return files


def annotation(value, more=()):
    for a, b in (("%", "%25"), ("\r", "%0D"), ("\n", "%0A"), *more):
        value = value.replace(a, b)
    return value


def main(argv):
    flags = {a for a in argv if a in ("--github", "--count", "--strict")}
    argv = [a for a in argv if a not in flags]
    since = None
    if argv[:1] == ["--since"] and len(argv) > 1:
        since, argv = argv[1], argv[2:]
    if any(a.startswith("--") for a in argv) or (not argv and since is None):
        print(__doc__, file=sys.stderr)
        return 2
    files = changed(since, argv) if since else {a: None for a in argv}
    rules, total, summary = word_rules(), 0, []
    for name, lines in sorted(files.items()):
        if SKIP.search(name) or not name.endswith((".md", ".html", ".htm")):
            continue
        text = Path(name).read_text(encoding="utf8")
        found = [f for f in check(name, text, rules) if lines is None or lines & set(range(f[0], f[1] + 1))]
        total += len(found)
        if "--count" in flags:
            print(f"{len(found):5} {len(text.split()):7} {name}")
            continue
        for first, _, message in found:
            if "--github" in flags:
                where = annotation(name, ((":", "%3A"), (",", "%2C")))
                print(f"::warning file={where},line={first},title=Text rules (docs/ENGLISH.md)::{annotation(message)}")
                shown = message.replace("|", "\\|").replace("<", "&lt;")
                summary.append(f"| {name.replace('|', '')}:{first} | {shown} |")
            else:
                print(f"{name}:{first}: {message}")
    print(f"english: {total} warnings")
    if summary and os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf8") as out:
            out.write(f"### Text rules: {total} warnings\n\nThey stop nothing. The rules are in docs/ENGLISH.md of n3xu5-rs.\n\n")
            out.write("| Where | What |\n|---|---|\n" + "\n".join(summary[:300]) + "\n")
    return 1 if total and "--strict" in flags else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
