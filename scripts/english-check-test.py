#!/usr/bin/env python3
"""The tests of english-check.py: `python3 -I scripts/english-check-test.py`."""

import contextlib
import importlib.util
import io
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("english_check", HERE / "english-check.py")
ec = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ec)
RULES = ec.word_rules()


def found(text, name="a.md"):
    return [(first, message) for first, _, message in ec.check(name, text, RULES)]


def said(text, name="a.md"):
    return " | ".join(message for _, message in found(text, name))


def words(n, start="The"):
    return " ".join([start] + ["word"] * (n - 1)) + "."


class Sentences(unittest.TestCase):
    def test_a_description_has_25_words(self):
        self.assertEqual(found(words(25)), [])
        self.assertIn("26 words, and a sentence has 25", said(words(26)))

    def test_an_instruction_has_20_words(self):
        self.assertEqual(found(words(20, "Open")), [])
        for text in (words(21, "Open"), "1. " + words(21, "Open"), "If it fails, " + words(18, "open")):
            self.assertIn("and an instruction has 20", said(text), text)

    def test_a_number_does_not_make_an_instruction(self):
        self.assertEqual(found("1. " + words(25)), [])

    def test_a_quote_can_end_a_sentence(self):
        self.assertEqual(found(words(15)[:-1] + ' "It ends here." ' + words(15)), [])

    def test_each_item_cell_and_heading_is_a_sentence_of_its_own(self):
        for text in ("- " + words(15) + "\n- " + words(15), "| " + words(15) + " | " + words(15) + " |",
                     "# " + words(15)[:-1] + "\n" + words(15), words(15)[:-1] + "\n\n" + words(15)):
            self.assertEqual(found(text), [], text)

    def test_a_sentence_goes_on_in_the_next_line(self):
        self.assertIn("30 words", said(words(15)[:-1] + "\n" + words(15).lower()))

    def test_these_are_one_word(self):
        for one in ("`a b c d e f`", '"a b c d e f"', "“a b c d e f”", "https://a.example/b-c/d?e=f", "well-known-thing",
                    "[a](https://x.example/y z)", "0.1.0-alpha.2", "File › Open Recent… › Last", "**a**", "it’s"):
            self.assertEqual(ec.count_words(ec.markdown(one).replace(ec.GAP, "").replace(ec.END, "")), 1, one)

    def test_parentheses_are_a_sentence_of_their_own(self):
        self.assertEqual(found(words(20)[:-1] + " (" + words(20)[:-1] + ") end."), [])
        self.assertIn("30 words", said("A word (" + words(30)[:-1] + ")."))

    def test_a_colon_before_a_capital_letter_ends_a_sentence(self):
        self.assertEqual(found("**Why:** " + words(25)), [])

    def test_a_paragraph_has_six_sentences(self):
        self.assertEqual(found("The cat sat down. " * 6), [])
        self.assertIn("7 sentences", said("The cat sat down. " * 7))


class Words(unittest.TestCase):
    def test_the_table_is_read(self):
        self.assertGreater(len(RULES), 40)
        self.assertNotIn("member", [w for w, _, _ in RULES], "the technical words are permitted")

    def test_a_word_of_the_table(self):
        self.assertIn('"via": through, or with'.split(":")[0], said("It comes via the server."))
        self.assertIn('"Prior to"', said("Prior to that, it stops."))
        self.assertIn('"log\nin"'.replace("\n", " "), said("You log\nin there."), "also over two lines")

    def test_these_are_not_a_word_of_the_table(self):
        for text in ("A viaduct.", "The API-via-HTTP way.", "You SHOULD stop.", "The adjustment.", "On May 4 it stops.", "The `via` field.",
                     'Nova said "ship it via mail".'):
            self.assertEqual(found(text), [], text)

    def test_short_forms(self):
        for word in ("don't", "can’t", "it's", "We'll", "you're", "I've", "there's"):
            self.assertIn("write the full words", said(f"Now {word} here."), word)
        self.assertEqual(found("The member's keys and Nova's yes."), [])

    def test_verb_forms(self):
        self.assertIn("simple present", said("The server is starting."))
        self.assertIn("simple past", said("The server has started."))
        self.assertIn("active voice", said("The file is written by the server."))
        self.assertEqual(found("There is nothing here. The file is open. The string is long. They have red hair."), [])

    def test_semicolon(self):
        self.assertEqual(len(found("It stops; it starts; it ends.")), 1, "one line for each sentence")
        self.assertEqual(found("Salt &amp; pepper.", "a.html"), [])


class Files(unittest.TestCase):
    def test_what_is_not_our_text(self):
        for text in ("```\ndon't via\n```", "~~~\ndon't\n~~~\n", "<!-- don't -->", "> *\"don't\nvia this\"*", "[x]: https://a.example don't",
                     "<!-- english: off -->\n\n| via; |\n\n<!-- english: on -->",
                     "<!-- craft-agents:start 1 -->\nYou don't; via.\n<!-- craft-agents:end -->"):
            self.assertEqual(found(text), [], text)

    def test_line_numbers(self):
        text = "# Title\n\n```sh\na\nb\n```\n\nGood text.\nIt comes\nvia mail.\n\n- one\n- don't\n"
        self.assertEqual([line for line, _ in found(text)], [9, 13])

    def test_one_lost_quote_mark_hides_one_paragraph_at_most(self):
        self.assertIn("full words", said('A 5" disk.\n\nYou don\'t.\n\nThe "end.'))

    def test_html(self):
        text = ('<style>a{b:c;}</style><h1>Hi</h1>\n<p>You <b>don&#39;t</b>\n<code>via; x</code> {{ via }}</p>'
                '{% if a; via %}<p class="via">Good.</p><script>via; don\'t</script><blockquote>don\'t</blockquote>')
        self.assertEqual([line for line, _ in found(text, "a.html")], [2])

    def test_files_that_stay_as_they_are(self):
        for name in ("upstream/a.md", "static/canary/README.md", "crates/x/tests/golden/a/README.md", "LICENSE-MIT", "docs/ROUTES-RS.md"):
            self.assertTrue(ec.SKIP.search(name), name)
        for name in ("README.md", "docs/design/VOTES.md", "static/learn/your-keys/index.html"):
            self.assertFalse(ec.SKIP.search(name), name)

    def test_this_page_and_its_own_rules(self):
        for page in ("docs/ENGLISH.md", "docs/DOCS.md"):
            self.assertEqual(found((HERE.parent / page).read_text(encoding="utf8")), [], page)


class Changes(unittest.TestCase):
    def run_in_a_repository(self, *args):
        git = ["git", "-c", "user.name=t", "-c", "user.email=t@example.org", "-c", "commit.gpgsign=false"]
        here = os.getcwd()
        with tempfile.TemporaryDirectory() as folder:
            os.chdir(folder)
            try:
                subprocess.run([*git, "init", "-q"], check=True)
                Path("a.md").write_text("Old: don't.\n\nGood text\nin two lines, but it's.\n")
                Path("c.rs").write_text("// x\n")
                subprocess.run([*git, "add", "."], check=True)
                subprocess.run([*git, "commit", "-qm", "1"], check=True)
                Path("a.md").write_text("Old: don't.\n\nNew text\nin two lines, but it's.\n")
                Path("b, c.md").write_text("You can't | <b>via</b> 100%.\n")
                Path("c.rs").write_text("// don't\n")
                subprocess.run([*git, "add", "."], check=True)
                out, summary = io.StringIO(), Path("summary")
                os.environ["GITHUB_STEP_SUMMARY"] = str(summary)
                with contextlib.redirect_stdout(out):
                    code = ec.main(["--since", "HEAD", *args])
                return code, out.getvalue(), summary.read_text() if summary.exists() else ""
            finally:
                os.environ.pop("GITHUB_STEP_SUMMARY", None)
                os.chdir(here)

    def test_only_the_paragraphs_that_changed(self):
        code, out, _ = self.run_in_a_repository()
        self.assertEqual(code, 0, "a warning stops nothing")
        self.assertIn("a.md:3:", out)
        self.assertNotIn("a.md:1:", out)
        self.assertNotIn("c.rs", out)
        self.assertIn("english: 3 warnings", out)

    def test_strict(self):
        self.assertEqual(self.run_in_a_repository("--strict")[0], 1)

    def test_github_marks(self):
        _, out, summary = self.run_in_a_repository("--github")
        self.assertIn("::warning file=b%2C c.md,line=1,", out)
        self.assertIn("| a.md:3 |", summary)

    def test_wrong_use(self):
        with contextlib.redirect_stderr(io.StringIO()):
            self.assertEqual(ec.main([]), 2)
            self.assertEqual(ec.main(["--what"]), 2)


if __name__ == "__main__":
    unittest.main()
