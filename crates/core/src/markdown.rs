//! The one Markdown renderer (D-42), moved out of `n3xu5-web`'s two copies.
//!
//! The email renderer's behaviour wins: quote depth is capped, `\r` handling, the link and
//! inline rules. The page renderer's site-path links are the only difference, chosen with
//! [`Links`]. This lives in `n3xu5-core` because it has to build for wasm32 and be shared by
//! every surface.
//!
//! JavaScript's regex semantics are emulated: `\s` is JS whitespace, `\d` is ASCII, `\w` is
//! `[A-Za-z0-9_]`, and `.` stops at `\r` as well as `\n`.

use std::sync::LazyLock;

use regex::{Captures, Regex};

/// Which link targets a renderer accepts.
///
/// - [`Links::Mail`]: `https://`, `http://` and `mailto:`.
/// - [`Links::Page`]: the same, plus a site path (`/` not followed by another `/` or a `\`) and
///   a fragment (`#`). Protocol-relative `//host` is not a site path, nor `/\host`, which
///   browsers read the same way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Links {
    Mail,
    Page,
}

/// JavaScript's `escHtml`: `& < > " '` → `&amp; &lt; &gt; &quot; &#39;`.
fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// JavaScript's `\s` as a character class body.
const JS_WS: &str =
    "\\t\\n\\x0B\\x0C\\r \\u00A0\\u1680\\u2000-\\u200A\\u2028\\u2029\\u202F\\u205F\\u3000\\uFEFF";

fn re(p: &str) -> Regex {
    Regex::new(
        &p.replace("\\S", &format!("[^{JS_WS}]"))
            .replace("\\s", &format!("[{JS_WS}]"))
            .replace("\\d", "[0-9]")
            .replace("\\w", "[A-Za-z0-9_]")
            .replace("(.+)", "([^\\n\\r\\u2028\\u2029]+)"),
    )
    .expect("static regex")
}

static CODE: LazyLock<Regex> = LazyLock::new(|| re(r"`([^`\n]+)`"));
static LINK_MAIL: LazyLock<Regex> =
    LazyLock::new(|| re(r#"\[([^\]\n]+)\]\((https?://[^\s)"<>]+|mailto:[^\s)"<>]+)\)"#));
static LINK_PAGE: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r#"\[([^\]\n]+)\]\((https?://[^\s)"<>]+|mailto:[^\s)"<>]+|/[^/\\\s)"<>][^\s)"<>]*|#[^\s)"<>]+)\)"#,
    )
});
static STRONG: LazyLock<Regex> = LazyLock::new(|| re(r"\*\*([^*\n]+)\*\*"));
static EM_STAR: LazyLock<Regex> = LazyLock::new(|| re(r"(^|[^*])\*([^*\n]+)\*"));
static EM_UNDER: LazyLock<Regex> = LazyLock::new(|| re(r"(^|[^A-Za-z0-9_])_([^_\n]+)_"));
static ANCHOR: LazyLock<Regex> = LazyLock::new(|| re(r"<a [^>]*>[\s\S]*?</a>"));
static BARE_URL: LazyLock<Regex> = LazyLock::new(|| re(r"(^|[\s(>])(https?://[^\s<]+)"));
static URL_TAIL: LazyLock<Regex> = LazyLock::new(|| re(r#"(?:[.,;:!?)]|&quot;|&#39;)+$"#));
static PLACEHOLDER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("\u{0}([0-9]+)\u{0}").expect("static regex"));
static LIST: LazyLock<Regex> = LazyLock::new(|| re(r"^\s*([-*]|\d+\.)\s+"));
static OL: LazyLock<Regex> = LazyLock::new(|| re(r"^\s*\d+\."));
static HR: LazyLock<Regex> = LazyLock::new(|| re(r"^(-{3,}|\*{3,}|_{3,})\s*$"));
static HEADING: LazyLock<Regex> = LazyLock::new(|| re(r"^(#{1,6})\s+(.+)$"));
static QUOTE: LazyLock<Regex> = LazyLock::new(|| re(r"^>\s?"));
static PARA_STOP: LazyLock<Regex> = LazyLock::new(|| re(r"^(```|#{1,6}\s|>\s?)"));

/// `s.replace(re, repl)` for a pattern that ends in a negative lookahead, which `regex`
/// lacks: a match followed by a char in `forbid` is rejected, and the search resumes one
/// character later, as a backtracking engine would.
fn replace_unless_followed(
    re: &Regex,
    s: &str,
    forbid: impl Fn(char) -> bool,
    repl: impl Fn(&Captures<'_>) -> String,
) -> String {
    let mut out = String::new();
    let (mut copied, mut at) = (0, 0);
    while at <= s.len() {
        let Some(c) = re.captures_at(s, at) else {
            break;
        };
        let m = c.get(0).expect("whole match");
        if s[m.end()..].chars().next().is_some_and(&forbid) {
            at = m.start() + s[m.start()..].chars().next().map_or(1, char::len_utf8);
            continue;
        }
        out.push_str(&s[copied..m.start()]);
        out.push_str(&repl(&c));
        copied = m.end();
        at = if m.end() > m.start() {
            m.end()
        } else {
            m.end() + 1
        };
    }
    out.push_str(&s[copied..]);
    out
}

fn inline(t: &str, links: Links) -> String {
    let mut codes: Vec<String> = Vec::new();
    let escaped = esc(t);
    let s = CODE.replace_all(&escaped, |c: &Captures<'_>| {
        codes.push(c[1].to_string());
        format!("\u{0}{}\u{0}", codes.len() - 1)
    });
    let s = match links {
        Links::Mail => {
            LINK_MAIL.replace_all(&s, "<a href=\"$2\" rel=\"noopener noreferrer\">$1</a>")
        }
        Links::Page => {
            LINK_PAGE.replace_all(&s, "<a href=\"$2\" rel=\"noopener noreferrer\">$1</a>")
        }
    };
    let s = STRONG.replace_all(&s, "<strong>$1</strong>");
    let s = replace_unless_followed(
        &EM_STAR,
        &s,
        |c| c == '*',
        |c| format!("{}<em>{}</em>", &c[1], &c[2]),
    );
    let s = replace_unless_followed(
        &EM_UNDER,
        &s,
        |c| c.is_ascii_alphanumeric() || c == '_',
        |c| format!("{}<em>{}</em>", &c[1], &c[2]),
    );
    // Bare URLs, outside the links already made.
    let mut out = String::new();
    let mut last = 0;
    let bare = |seg: &str| {
        BARE_URL
            .replace_all(seg, |c: &Captures<'_>| {
                let u = &c[2];
                let x = URL_TAIL.replace(u, "");
                format!(
                    "{}<a href=\"{x}\" rel=\"noopener noreferrer\">{x}</a>{}",
                    &c[1],
                    &u[x.len()..]
                )
            })
            .into_owned()
    };
    for m in ANCHOR.find_iter(&s) {
        out.push_str(&bare(&s[last..m.start()]));
        out.push_str(m.as_str());
        last = m.end();
    }
    out.push_str(&bare(&s[last..]));
    PLACEHOLDER
        .replace_all(&out, |c: &Captures<'_>| {
            let n: usize = c[1].parse().unwrap_or(usize::MAX);
            format!(
                "<code>{}</code>",
                codes.get(n).map_or("undefined", String::as_str)
            )
        })
        .into_owned()
}

fn js_trim_empty(s: &str) -> bool {
    s.chars().all(|c| {
        matches!(
            c,
            '\t' | '\n'
                | '\u{0B}'
                | '\u{0C}'
                | '\r'
                | ' '
                | '\u{A0}'
                | '\u{1680}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202F}'
                | '\u{205F}'
                | '\u{3000}'
                | '\u{FEFF}'
        ) || ('\u{2000}'..='\u{200A}').contains(&c)
    })
}

/// How deep quotes may nest before the rest is shown as plain text. The renderer calls itself
/// once per level, and a body is up to 21 MiB: without a limit, a body of nothing but `>` ran the
/// stack out and took the whole server with it (audit 2026-11-11). Real mail threads don't get
/// near this.
const MAX_QUOTE_DEPTH: usize = 32;

/// The reference's `renderMarkdown`, with the email rules and the chosen link targets.
pub fn render(src: &str, links: Links) -> String {
    render_at(src, 0, links)
}

fn render_at(src: &str, depth: usize, links: Links) -> String {
    let src = src.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = src.split('\n').collect();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let ln = lines[i];
        if ln.starts_with("```") {
            let mut buf = Vec::new();
            i += 1;
            while i < lines.len() && !lines[i].starts_with("```") {
                buf.push(lines[i]);
                i += 1;
            }
            i += 1;
            out.push(format!("<pre>{}</pre>", esc(&buf.join("\n"))));
        } else if js_trim_empty(ln) {
            i += 1;
        } else if let Some(m) = HEADING.captures(ln) {
            let n = m[1].len();
            out.push(format!("<h{n}>{}</h{n}>", inline(&m[2], links)));
            i += 1;
        } else if HR.is_match(ln) {
            out.push("<hr>".into());
            i += 1;
        } else if QUOTE.is_match(ln) {
            let mut buf = Vec::new();
            while i < lines.len() && QUOTE.is_match(lines[i]) {
                buf.push(QUOTE.replace(lines[i], "").into_owned());
                i += 1;
            }
            let inner = buf.join("\n");
            out.push(format!(
                "<blockquote>{}</blockquote>",
                if depth < MAX_QUOTE_DEPTH {
                    render_at(&inner, depth + 1, links)
                } else {
                    format!("<p>{}</p>", esc(&inner))
                }
            ));
        } else if LIST.is_match(ln) {
            let tag = if OL.is_match(ln) { "ol" } else { "ul" };
            let mut items = Vec::new();
            while i < lines.len() && LIST.is_match(lines[i]) {
                items.push(format!(
                    "<li>{}</li>",
                    inline(&LIST.replace(lines[i], ""), links)
                ));
                i += 1;
            }
            out.push(format!("<{tag}>{}</{tag}>", items.concat()));
        } else {
            let mut buf = vec![ln];
            i += 1;
            while i < lines.len()
                && !js_trim_empty(lines[i])
                && !PARA_STOP.is_match(lines[i])
                && !LIST.is_match(lines[i])
                && !HR.is_match(lines[i])
            {
                buf.push(lines[i]);
                i += 1;
            }
            out.push(format!(
                "<p>{}</p>",
                buf.iter()
                    .map(|l| inline(l, links))
                    .collect::<Vec<_>>()
                    .join("<br>")
            ));
        }
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_body_of_nothing_but_quote_marks_renders_instead_of_overflowing() {
        // 200,000 levels overflowed the stack before the depth limit.
        let html = render(&">".repeat(200_000), Links::Mail);
        assert_eq!(html.matches("<blockquote>").count(), MAX_QUOTE_DEPTH + 1);
        assert_eq!(
            render("> a\n>> b", Links::Mail),
            render_at("> a\n>> b", 0, Links::Mail)
        );
        assert!(render("> a\n>> b", Links::Mail).contains("<blockquote><p>a</p>"));
    }

    #[test]
    fn page_links_accept_site_paths_and_fragments_only() {
        let a = render("[a](/x)", Links::Page);
        assert!(a.contains("<a href=\"/x\""), "{a}");
        let b = render("[b](#y)", Links::Page);
        assert!(b.contains("<a href=\"#y\""), "{b}");
        // Protocol-relative and script URLs stay literal text.
        let c = render("[c](//evil.example)", Links::Page);
        assert!(c.contains("[c](//evil.example)"), "{c}");
        assert!(!c.contains("<a "), "{c}");
        // Browsers read `/\host` as `//host`.
        let slash = render("[s](/\\evil.example)", Links::Page);
        assert!(!slash.contains("<a "), "{slash}");
        let d = render("[d](javascript:alert(1))", Links::Page);
        assert!(d.contains("[d](javascript:alert(1))"), "{d}");
        assert!(!d.contains("<a "), "{d}");
        // An https link's `&` is escaped exactly once.
        let e = render("[e](https://x.example/?a=1&b=2)", Links::Page);
        assert!(e.contains("&amp;"), "{e}");
        assert!(!e.contains("&amp;amp;"), "{e}");
    }

    #[test]
    fn headings_run_to_six_for_both_kinds() {
        assert_eq!(render("#### four", Links::Mail), "<h4>four</h4>");
        assert_eq!(render("#### four", Links::Page), "<h4>four</h4>");
        assert_eq!(render("###### six", Links::Mail), "<h6>six</h6>");
    }
}
