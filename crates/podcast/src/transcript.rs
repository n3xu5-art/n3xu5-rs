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

/// `<v Name>` at the start of a cue, as WebVTT marks who speaks.
fn voice(s: &str) -> Option<&str> {
    let v = s.trim_start().strip_prefix("<v")?;
    let name = v[..v.find('>')?]
        .trim_start_matches(|c: char| !c.is_whitespace())
        .trim();
    (!name.is_empty()).then_some(name)
}

/// The lines, in the order of the file. `None` if this is not a transcript that we can read. Short
/// pieces of one sentence by one person come together, because some files have three words a cue.
pub fn parse(text: &str) -> Option<Vec<Line>> {
    let mut out: Vec<Line> = Vec::new();
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    let mut any = false;
    while let Some(l) = lines.next() {
        // Heads, numbers, notes and styles have no arrow.
        let Some((from, _)) = l.split_once("-->") else {
            continue;
        };
        let Some(start) = time(from) else { continue };
        any = true;
        let words: Vec<&str> = lines
            .by_ref()
            .take_while(|l| !l.trim().is_empty())
            .collect();
        let words = words.join(" ");
        let who = voice(&words).map(|w| crate::notes::plain(w, 100));
        let text = crate::notes::plain(&words, 2000);
        if text.is_empty() {
            continue;
        }
        match out.last_mut() {
            Some(last)
                if (who.is_none() || last.who == who)
                    && last.text.len() + text.len() < 200
                    && !last.text.ends_with(['.', '?', '!', '…', '。']) =>
            {
                last.text.push(' ');
                last.text.push_str(&text);
            }
            _ => out.push(Line { start, who, text }),
        }
    }
    any.then_some(out)
}
