//! A message as Markdown. `n3xu5_core::markdown` reads it, as on the website, and gives a small and
//! fixed set of tags; this draws them. A link shows its address: words can say one place and lead to
//! another.

use egui::text::{LayoutJob, TextFormat};
use egui::{FontId, Ui};
use n3xu5_core::markdown::{Links, render};

use crate::look;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Run {
    pub text: String,
    pub strong: bool,
    pub em: bool,
    pub code: bool,
    pub link: bool,
}

/// One paragraph, line of a list, heading or block of code.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Block {
    /// How deep it is quoted.
    pub quoted: usize,
    /// 1 to 6, or 0 for text that is no heading.
    pub heading: usize,
    /// In front of a line of a list.
    pub mark: String,
    pub rule: bool,
    pub runs: Vec<Run>,
}

fn plain(escaped: &str) -> String {
    escaped
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

/// The blocks of `text`, in sequence.
pub fn blocks(text: &str) -> Vec<Block> {
    let html = render(text, Links::Mail);
    let mut out: Vec<Block> = Vec::new();
    let (mut now, mut style) = (Block::default(), Run::default());
    let mut quoted = 0;
    // The number of the next line, in a list that has numbers.
    let mut number = None;
    let mut to = String::new();
    let mut said = String::new();
    // The text is escaped, so each `<` begins a tag.
    for part in html.split('<') {
        let (tag, words) = part.split_once('>').unwrap_or(("", part));
        let name = tag.split(' ').next().unwrap_or_default();
        match name {
            "p" | "pre" | "li" | "hr" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                now = Block {
                    quoted,
                    ..Block::default()
                };
                style = Run {
                    code: name == "pre",
                    ..Run::default()
                };
                if let Some(n) = name.strip_prefix('h').and_then(|n| n.parse().ok()) {
                    now.heading = n;
                }
                if name == "li" {
                    now.mark = number.map_or("•".to_string(), |n| format!("{n}."));
                    number = number.map(|n| n + 1);
                }
                if name == "hr" {
                    now.rule = true;
                    out.push(std::mem::take(&mut now));
                }
            }
            "/p" | "/pre" | "/li" | "/h1" | "/h2" | "/h3" | "/h4" | "/h5" | "/h6" => {
                out.push(std::mem::take(&mut now));
            }
            "ol" => number = Some(1),
            "ul" => number = None,
            "blockquote" => quoted += 1,
            "/blockquote" => quoted -= 1,
            "strong" | "/strong" => style.strong = name == "strong",
            "em" | "/em" => style.em = name == "em",
            "code" | "/code" => style.code = name == "code",
            "a" => {
                style.link = true;
                said.clear();
                to = plain(tag.split('"').nth(1).unwrap_or_default());
            }
            "/a" => {
                if said != to {
                    now.runs.push(Run {
                        text: format!(" ({to})"),
                        ..style.clone()
                    });
                }
                style.link = false;
            }
            "br" => now.runs.push(Run {
                text: "\n".to_string(),
                ..Run::default()
            }),
            _ => {}
        }
        // Between two blocks there is only the end of a line.
        let outside = matches!(name, "" | "hr" | "ol" | "ul" | "blockquote")
            || (name.starts_with('/') && !matches!(name, "/strong" | "/em" | "/code" | "/a"));
        if !words.is_empty() && !outside {
            let text = plain(words);
            said.push_str(&text);
            now.runs.push(Run {
                text,
                ..style.clone()
            });
        }
    }
    out
}

pub fn show(ui: &mut Ui, text: &str) {
    let p = look::of(ui);
    let body = egui::TextStyle::Body.resolve(ui.style()).size;
    for b in blocks(text) {
        if b.rule {
            ui.separator();
            continue;
        }
        let size = match b.heading {
            0 => body,
            1 => body * 1.5,
            2 => body * 1.25,
            _ => body * 1.1,
        };
        let mut job = LayoutJob::default();
        for r in &b.runs {
            let mut f = TextFormat::simple(FontId::proportional(size), p.fg);
            if r.code {
                f.font_id = FontId::monospace(size);
                f.background = p.bg2;
            }
            if b.quoted > 0 {
                f.color = p.dim;
            }
            if r.link || r.strong || b.heading > 0 {
                f.color = p.accent;
            }
            f.italics = r.em;
            // Not by color alone: strong words have the same one.
            if r.link {
                f.underline = egui::Stroke::new(1.0, p.accent);
            }
            job.append(&r.text, 0.0, f);
        }
        ui.horizontal_top(|ui| {
            ui.add_space(16.0 * b.quoted as f32);
            if !b.mark.is_empty() {
                ui.add_space(8.0);
                ui.label(&b.mark);
            }
            ui.add(egui::Label::new(job).wrap());
        });
        ui.add_space(4.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(text: &str) -> Vec<String> {
        blocks(text)
            .iter()
            .map(|b| {
                let words: String = b.runs.iter().map(|r| r.text.as_str()).collect();
                let quote = ">".repeat(b.quoted);
                let line = if b.rule { "---" } else { "" };
                format!("{quote}{}{}{line}{words}", "#".repeat(b.heading), b.mark)
            })
            .collect()
    }

    #[test]
    fn each_kind_of_block_keeps_its_words() {
        let text = "# Plan\n\nHi **you** & <me>,\nline *two*\n\n- a\n- b\n\n1. x\n2. y\n\n> said\n>> deeper\n\n---\n```\nlet a = \"<b>\";\n\n  c\n```\nend";
        assert_eq!(
            said(text),
            [
                "#Plan",
                "Hi you & <me>,\nline two",
                "•a",
                "•b",
                "1.x",
                "2.y",
                ">said",
                ">>deeper",
                "---",
                "let a = \"<b>\";\n\n  c",
                "end"
            ]
        );
        let hi = &blocks(text)[1].runs;
        assert!(hi.iter().any(|r| r.strong && r.text == "you"));
        assert!(hi.iter().any(|r| r.em && r.text == "two"));
        assert!(hi.iter().all(|r| !r.strong || r.text == "you"));
        assert!(blocks(text)[9].runs[0].code);
    }

    #[test]
    fn a_link_says_where_it_goes() {
        let text = "[your bank](https://bad.example/?a=1&b=2) or https://good.example/x.";
        assert_eq!(
            said(text),
            ["your bank (https://bad.example/?a=1&b=2) or https://good.example/x."]
        );
        assert_eq!(said("[a](javascript:b)"), ["[a](javascript:b)"]);
    }

    #[test]
    fn a_message_that_is_not_markdown_loses_nothing() {
        for text in [
            "",
            "\n\n",
            "a < b > c &amp; d",
            "<b>x</b> </p> &lt;",
            "5 * 3 = 15",
        ] {
            assert_eq!(said(text).join("\n"), text.trim_matches('\n'), "{text:?}");
        }
    }
}
