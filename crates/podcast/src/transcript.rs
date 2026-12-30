//! Transcripts in WebVTT and SubRip, as lines with a time. The two differ in little: a head, and a
//! full stop or a comma before the parts of a second.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Line {
    /// Seconds from the start.
    pub start: f64,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub who: Option<String>,
    pub text: String,
}

/// `hh:mm:ss.mmm`, `mm:ss.mmm`, or with a comma.
fn time(s: &str) -> Option<f64> {
    let s = s.trim().replace(',', ".");
    let mut total = 0.0;
    let mut parts = 0;
    for p in s.split(':') {
        let ok =
            !p.is_empty() && p.len() <= 12 && p.bytes().all(|b| b.is_ascii_digit() || b == b'.');
        total = total * 60.0 + p.parse::<f64>().ok().filter(|_| ok)?;
        parts += 1;
    }
    ((2..=3).contains(&parts) && total < 864_000.0).then_some(total)
}

/// The parts of a cue that one person says: `<v Name>` begins each, as WebVTT marks who speaks.
fn voices(cue: &str) -> impl Iterator<Item = (Option<&str>, &str)> {
    let first = cue.find("<v").unwrap_or(cue.len());
    let named = cue[first..].split("<v").skip(1).map(|p| {
        // `<v.loud Name>words`
        let (head, words) = p.split_once('>').unwrap_or(("", p));
        let name = head.split_once(char::is_whitespace).map(|(_, n)| n.trim());
        (name.filter(|n| !n.is_empty()), words)
    });
    std::iter::once((None, &cue[..first])).chain(named)
}

/// WebVTT's own marks inside a cue: a class, a language, and the time of a word (`<00:00:01.500>`).
fn is_mark(tag: &str) -> bool {
    let name = tag.trim_start_matches('/').split(['.', ' ']).next();
    matches!(name, Some("c" | "v" | "lang" | "ruby" | "rt")) || time(tag).is_some()
}

fn no_marks(s: &str) -> String {
    let mut out = String::new();
    let mut parts = s.split('<');
    out.push_str(parts.next().unwrap_or(""));
    for p in parts {
        match p.split_once('>').filter(|(tag, _)| is_mark(tag)) {
            Some((_, rest)) => out.push_str(rest),
            None => out.extend(["<", p]),
        }
    }
    out
}

/// The most lines of one transcript: some days of speech.
const MOST: usize = 20_000;

fn push(out: &mut Vec<Line>, start: f64, cue: &str) {
    for (who, words) in voices(cue).take(100) {
        let who = who.map(|w| crate::notes::plain(w, 100));
        let text = crate::notes::plain(&no_marks(words), 2000);
        if text.is_empty() {
            continue;
        }
        match out.last_mut() {
            Some(last)
                if last.who == who
                    && last.text.len() + text.len() < 200
                    && !last.text.ends_with(['.', '?', '!', '…', '。']) =>
            {
                last.text.push(' ');
                last.text.push_str(&text);
            }
            _ => out.push(Line { start, who, text }),
        }
    }
}

/// The lines, in the order of the file. `None` if this is not a transcript that we can read. Short
/// pieces of one sentence by one person come together, because some files have three words a cue.
pub fn parse(text: &str) -> Option<Vec<Line>> {
    let mut out: Vec<Line> = Vec::new();
    let mut cue: Option<(f64, String)> = None;
    let mut any = false;
    for l in text.trim_start_matches('\u{feff}').lines() {
        // Heads, notes and styles come before a line with an arrow, or after an empty one.
        let start = l.split_once("-->").and_then(|(from, _)| time(from));
        if start.is_some() || l.trim().is_empty() {
            if let Some((at, mut words)) = cue.take() {
                // Some files have no empty line between cues. Then the number of this one is the
                // last line of the one before.
                if start.is_some() {
                    let number = words.trim_end().rfind('\n').map_or(0, |i| i + 1);
                    if words[number..].trim().bytes().all(|b| b.is_ascii_digit()) {
                        words.truncate(number);
                    }
                }
                push(&mut out, at, &words);
                if out.len() >= MOST {
                    return Some(out);
                }
            }
            cue = start.map(|s| (s, String::new()));
            any |= start.is_some();
        } else if let Some((_, words)) = &mut cue {
            words.push_str(l);
            words.push('\n');
        }
    }
    if let Some((at, words)) = cue {
        push(&mut out, at, &words);
    }
    any.then_some(out)
}
