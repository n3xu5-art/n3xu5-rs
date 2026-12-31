//! Names that a member cannot take, because they look like an admin or the system.
//!
//! The list is `reserved-names.txt`, for a person to edit. The rules here find the look-alikes, and leave usual names
//! alone: `admin` stops `adm1n`, `Admin-Bob` and `admins`, and not `adminton`.

use std::sync::LazyLock;

/// The words of each section of the list.
#[derive(Default)]
struct List {
    anywhere: Vec<&'static [u8]>,
    parts: Vec<&'static [u8]>,
    words: Vec<&'static [u8]>,
    addresses: Vec<&'static [u8]>,
    beside: Vec<&'static [u8]>,
    /// (group, name)
    inbox: Vec<(&'static str, &'static str)>,
}

static LIST: LazyLock<List> = LazyLock::new(|| {
    let mut list = List::default();
    // Before the first heading, and under one that we do not know, a word is refused with the most care.
    let mut section = &mut list.anywhere;
    let (mut group, mut inbox) = ("", Vec::new());
    for line in include_str!("../reserved-names.txt").lines() {
        match line.trim() {
            "[anywhere]" => section = &mut list.anywhere,
            "[parts]" => section = &mut list.parts,
            "[words]" => section = &mut list.words,
            "[addresses]" => section = &mut list.addresses,
            "[beside]" => section = &mut list.beside,
            l if l.starts_with("[inbox ") => {
                group = l.trim_start_matches("[inbox ").trim_end_matches(']');
            }
            l if l.starts_with('#') => {}
            l if !group.is_empty() => {
                inbox.extend(l.split_whitespace().map(|name| (group, name)));
            }
            l => section.extend(l.split_whitespace().map(str::as_bytes)),
        }
    }
    list.inbox = inbox;
    list
});

/// The group whose inbox gets the mail to this name, if one does. Only the name itself, with or without `-`, `_` and
/// `.`: mail to a look-alike is mostly spam.
pub fn inbox(name: &str) -> Option<&'static str> {
    let plain: String = name
        .chars()
        .filter(|c| !matches!(c, '-' | '_' | '.'))
        .map(|c| c.to_ascii_lowercase())
        .collect();
    let found = LIST.inbox.iter().find(|(_, n)| *n == plain);
    found.map(|(group, _)| *group)
}

/// Does the typed letter look like this letter of the list? A number in the list is only itself.
fn alike(typed: u8, letter: u8, long: bool) -> bool {
    if typed.eq_ignore_ascii_case(&letter) {
        return true;
    }
    match letter {
        b'a' => typed == b'4',
        b'b' => typed == b'8',
        b'e' => typed == b'3',
        b'g' => matches!(typed, b'9' | b'6'),
        b'i' => typed == b'1' || (long && typed == b'l'),
        // A large I looks like a small l.
        b'l' => matches!(typed, b'1' | b'I'),
        b'o' => typed == b'0',
        b's' => typed == b'5',
        b't' => typed == b'7',
        b'z' => typed == b'2',
        _ => false,
    }
}

/// Each place where `word` can end, if it starts at `from`.
fn ends(typed: &[u8], from: usize, word: &[u8]) -> Vec<usize> {
    let long = word.len() >= 5;
    let mut at = vec![from];
    for (n, &letter) in word.iter().enumerate() {
        let mut next = Vec::new();
        for &p in &at {
            let rest = &typed[p..];
            if rest.first().is_some_and(|&t| alike(t, letter, long)) {
                next.push(p + 1);
            }
            // The same letter two times: "supporrt".
            if long
                && n > 0
                && rest.len() > 1
                && alike(rest[0], word[n - 1], false)
                && alike(rest[1], letter, long)
            {
                next.push(p + 2);
            }
            let pair: &[u8] = match letter {
                b'm' if long => b"rn",
                b'w' if long => b"vv",
                _ => b"",
            };
            if !pair.is_empty() && rest.len() > 1 && rest[..2].eq_ignore_ascii_case(pair) {
                next.push(p + 2);
            }
        }
        next.sort_unstable();
        next.dedup();
        at = next;
    }
    // The plural, and the last letter two times.
    for p in at.clone() {
        let rest = &typed[p..];
        let s = |i: usize| {
            rest.get(i)
                .is_some_and(|&t| alike(t, b's', false) || t.eq_ignore_ascii_case(&b'z'))
        };
        if s(0)
            || (long
                && rest
                    .first()
                    .is_some_and(|&t| alike(t, word[word.len() - 1], false)))
        {
            at.push(p + 1);
        }
        if matches!(word.last(), Some(b's' | b'x' | b'h'))
            && rest.first().is_some_and(|&t| alike(t, b'e', false))
            && s(1)
        {
            at.push(p + 2);
        }
    }
    at
}

/// Is all of `typed` made of words of the list, with one at least that `counts`? `marks` are the places between two
/// parts of the name. One of the `others` with three letters or fewer must stand between marks: "it-support" is
/// refused, and "modesto" (mod, es, to) is not.
fn only_words(typed: &[u8], marks: &[usize], counts: &[&[&[u8]]], others: &[&[&[u8]]]) -> bool {
    // For each place: can we be there, and did a word that counts bring us there?
    let mut seen = vec![[false; 2]; typed.len() + 1];
    seen[0][0] = true;
    for p in 0..typed.len() {
        for counted in [false, true] {
            if !seen[p][usize::from(counted)] {
                continue;
            }
            if typed[p].is_ascii_digit() {
                seen[p + 1][usize::from(counted)] = true;
            }
            for word in counts.iter().copied().flatten() {
                for e in ends(typed, p, word) {
                    seen[e][1] = true;
                }
            }
            for word in others.iter().copied().flatten() {
                let short = word.len() <= 3;
                if short && !marks.contains(&p) {
                    continue;
                }
                for e in ends(typed, p, word) {
                    if !short || marks.contains(&e) {
                        seen[e][usize::from(counted)] = true;
                    }
                }
            }
        }
    }
    seen[typed.len()][1]
}

/// The parts of a name: between marks, and where a large letter follows a small one.
fn parts(name: &str) -> Vec<Vec<u8>> {
    let mut out = vec![Vec::new()];
    let mut before = b'-';
    for b in name.bytes() {
        if !b.is_ascii_alphanumeric() || (before.is_ascii_lowercase() && b.is_ascii_uppercase()) {
            out.push(Vec::new());
        }
        if b.is_ascii_alphanumeric()
            && let Some(part) = out.last_mut()
        {
            part.push(b);
        }
        before = b;
    }
    out.retain(|p| !p.is_empty());
    out
}

/// Does this name look like an admin, the system, or one of our services?
pub fn reserved(name: &str) -> bool {
    let list = &*LIST;
    let parts = parts(name);
    let whole = parts.concat();
    let mut marks = vec![0];
    for p in &parts {
        marks.push(marks[marks.len() - 1] + p.len());
    }
    if whole.is_empty() {
        return false;
    }
    let anywhere = |w: &&[u8]| (0..whole.len()).any(|p| !ends(&whole, p, w).is_empty());
    list.anywhere.iter().any(anywhere)
        || parts
            .iter()
            .any(|p| only_words(p, &[], &[&list.parts], &[]))
        || only_words(
            &whole,
            &marks,
            &[&list.parts, &list.words],
            &[&list.addresses, &list.beside],
        )
        || list
            .addresses
            .iter()
            .any(|w| ends(&whole, 0, w).contains(&whole.len()))
}
