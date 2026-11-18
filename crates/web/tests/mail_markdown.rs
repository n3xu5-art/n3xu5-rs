//! RS-33: webmail's Markdown (the HTML part of unencrypted mail, and the browser's reader via
//! `/md.mjs`) must render exactly as the reference does. The reference's renderer is
//! `static/js/md.mjs` byte for byte, so this runs it under node on tricky inputs and compares.

mod common;

use common::ROOT;

const CASES: &[&str] = &[
    "# Title\n\nSome **bold**, *em* and _em_ text.",
    "**a *b* c** and *x**y* and snake_case_name and _lead and trail_",
    "a*b*c *not**  ***x*** **",
    "`code <b>` then `more` and ``empty``",
    "[link](https://example.org/?a=1&b=2) [m](mailto:x@y.z) [bad](javascript:alert(1)) [t](http://x \"t\")",
    "bare https://example.org/path?q=1&r=2. and (https://x.example/a), https://y.example/\"q\"",
    "see <https://example.org> and https://a.example/`code`",
    "> quote\n> more **bold**\n>\n> # inner\n\nafter",
    "- one\n- two\n* three\n1. a\n2. b\n  3. indented\n\n10. ten",
    "---\n***\n___\n- - -\n--",
    "```\nfenced <b>\n# not heading\n```\nafter\n```\nunclosed",
    // Headings 4–6 are a deliberate divergence (RS-110, D-42): the reference's `/md.mjs`
    // stops at 3, while the server renderer now goes to 6. Their output is covered by
    // `n3xu5-core`'s `headings_run_to_six_for_both_kinds`.
    "line one\nline two\n### h3\n#nohash",
    "para\n- list breaks it\npara again\n> quote breaks it",
    "\r\nwindows\r\nlines\rold mac\n\n\u{a0}\nnbsp line",
    "unicode ✓ ünïcödé *ß* _日本_ https://例え.テスト/パス",
    "_a_b_ x_y_ (_p_) *[s](https://s.example)*",
    "**unclosed *em and `tick",
    "",
];

#[test]
fn render_markdown_matches_the_reference() {
    let script = format!(
        "import {{ renderMarkdown }} from '{ROOT}/static/js/md.mjs';\n\
         const cases = JSON.parse(process.argv[1]);\n\
         process.stdout.write(JSON.stringify(cases.map(renderMarkdown)));"
    );
    let out = std::process::Command::new("node")
        .args(["--input-type=module", "-e", &script])
        .arg(serde_json::to_string(CASES).unwrap())
        .output()
        .expect("node");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let want: Vec<String> = serde_json::from_slice(&out.stdout).unwrap();
    for (case, want) in CASES.iter().zip(want) {
        assert_eq!(
            n3xu5_web::apps::mail_send::render_markdown(case),
            want,
            "input: {case:?}"
        );
    }
}
