//! HTML that a stranger wrote, as words. [`clean`] writes new HTML that has only paragraphs, lists,
//! line breaks and links; [`plain`] gives one line of text. Both read the text one time from start
//! to end, so a hostile one costs only its length.

use std::collections::HashSet;
use std::sync::LazyLock;

use crate::web_address;

/// One piece of HTML.
enum Piece<'a> {
    Text(&'a str),
    /// The name in small letters, whether it closes, and the text between the name and `>`.
    Tag(String, bool, &'a str),
}

/// The text that is left, and how much of its end has no `>`: a `<` there opens nothing.
struct Pieces<'a>(&'a str, usize);

impl<'a> Pieces<'a> {
    fn new(s: &'a str) -> Self {
        Self(s, s.len() - s.rfind('>').map_or(0, |i| i + 1))
    }

    /// Whether a tag opens at `s`, which is the end of the text and begins with `<`.
    fn opens(&self, s: &str) -> bool {
        s.len() > self.1 && is_markup(&s[1..])
    }
}

impl<'a> Iterator for Pieces<'a> {
    type Item = Piece<'a>;

    fn next(&mut self) -> Option<Piece<'a>> {
        loop {
            let s = self.0;
            if s.is_empty() {
                return None;
            }
            let Some(rest) = s.strip_prefix('<').filter(|_| self.opens(s)) else {
                // Up to the next `<` that opens something. All others are text: `a < b`, `vector<int>`.
                let mut end = s.len();
                for (i, _) in s.match_indices('<').filter(|(i, _)| *i > 0) {
                    if self.opens(&s[i..]) {
                        end = i;
                        break;
                    }
                }
                self.0 = &s[end..];
                return Some(Piece::Text(&s[..end]));
            };
            if let Some(comment) = rest.strip_prefix("!--") {
                self.0 = comment.find("-->").map_or("", |i| &comment[i + 3..]);
                continue;
            }
            let end = tag_end(rest);
            let inside = &rest[..end];
            self.0 = rest.get(end + 1..).unwrap_or("");
            if inside.starts_with(['!', '?']) {
                continue;
            }
            let (inside, closes) = match inside.strip_prefix('/') {
                Some(i) => (i, true),
                None => (inside, false),
            };
            let at = inside
                .find(|c: char| c.is_ascii_whitespace() || c == '/')
                .unwrap_or(inside.len());
            let name = inside[..at].to_ascii_lowercase();
            // What is inside these is not for a reader.
            if !closes && matches!(name.as_str(), "script" | "style" | "template" | "title") {
                self.0 = after_close(self.0, &name);
                continue;
            }
            return Some(Piece::Tag(name, closes, &inside[at..]));
        }
    }
}

/// The names of HTML that feeds use. Anything else in `<…>` is text: an address, a word of a program.
static TAGS: LazyLock<HashSet<&str>> = LazyLock::new(|| {
    "a abbr address article aside audio b bdi bdo big blockquote body br button caption center cite \
     code col dd del details dfn div dl dt em embed fieldset figcaption figure font footer form h1 h2 \
     h3 h4 h5 h6 head header hr html i iframe img input ins kbd label legend li link main mark math \
     menu meta nav noscript object ol option p picture pre q s samp script section select small \
     source span strike strong style sub summary sup svg table tbody td template textarea tfoot th \
     thead time title tr tt u ul var video wbr"
        .split_whitespace()
        .collect()
});

/// After a `<`: the name of a tag, with or without `/`; or `!--`, `!doctype`, `![CDATA[`, `?xml`.
fn is_markup(rest: &str) -> bool {
    if rest.starts_with(['!', '?']) {
        return true;
    }
    let rest = rest.strip_prefix('/').unwrap_or(rest);
    let mut end = rest.bytes().take(12);
    let end = end
        .position(|b| !b.is_ascii_alphanumeric())
        .unwrap_or(rest.len().min(12));
    let (Some(name), Some(after)) = (rest.get(..end), rest.get(end..)) else {
        return false;
    };
    let known = TAGS.contains(name.to_ascii_lowercase().as_str());
    (known && after.starts_with(|c: char| c.is_ascii_whitespace() || matches!(c, '>' | '/')))
        // `<o:p>` and the like come from office programs.
        || (name.len() == 1 && after.starts_with(":p"))
}

/// Where a tag ends: the first `>` that is not in quotation marks (after a `=`).
fn tag_end(s: &str) -> usize {
    let (mut quote, mut value) = (None, false);
    for (i, b) in s.bytes().enumerate() {
        match (quote, b) {
            (Some(q), _) if b == q => quote = None,
            (Some(_), _) => {}
            (None, b'>') => return i,
            (None, b'"' | b'\'') if value => quote = Some(b),
            (None, _) if b.is_ascii_whitespace() => {}
            (None, _) => value = b == b'=',
        }
    }
    s.len()
}

/// The text after `</name>`, or nothing if it never closes.
fn after_close<'a>(s: &'a str, name: &str) -> &'a str {
    for (i, _) in s.match_indices("</") {
        let rest = &s[i + 2..];
        if rest
            .get(..name.len())
            .is_some_and(|n| n.eq_ignore_ascii_case(name))
        {
            return rest.find('>').map_or("", |e| &rest[e + 1..]);
        }
    }
    ""
}

/// The value of `href` in the text of a tag.
fn href(mut s: &str) -> Option<String> {
    loop {
        s = s.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '/');
        let at = s.find(|c: char| c == '=' || c.is_ascii_whitespace())?;
        let name = &s[..at];
        s = s[at..].trim_start();
        let Some(v) = s.strip_prefix('=') else {
            continue;
        };
        let v = v.trim_start();
        let (value, rest) = match v.chars().next()? {
            q @ ('"' | '\'') => v[1..].split_once(q).unwrap_or((&v[1..], "")),
            _ => v.split_at(v.find(|c: char| c.is_ascii_whitespace()).unwrap_or(v.len())),
        };
        if name.eq_ignore_ascii_case("href") {
            return web_address(&unescape(value));
        }
        s = rest;
    }
}

/// The names of HTML 4 for U+00A0 to U+00FF, in order.
static LATIN: LazyLock<Vec<&str>> = LazyLock::new(|| {
    "nbsp iexcl cent pound curren yen brvbar sect uml copy ordf laquo not shy reg macr deg plusmn sup2 \
sup3 acute micro para middot cedil sup1 ordm raquo frac14 frac12 frac34 iquest Agrave Aacute Acirc Atilde Auml Aring \
AElig Ccedil Egrave Eacute Ecirc Euml Igrave Iacute Icirc Iuml ETH Ntilde Ograve Oacute Ocirc Otilde Ouml times Oslash \
Ugrave Uacute Ucirc Uuml Yacute THORN szlig agrave aacute acirc atilde auml aring aelig ccedil egrave eacute ecirc euml \
igrave iacute icirc iuml eth ntilde ograve oacute ocirc otilde ouml divide oslash ugrave uacute ucirc uuml yacute thorn \
yuml"
    .split(' ')
    .collect()
});

/// The character that `&name;` stands for: `#233`, `#xE9`, `amp`, `eacute`…
pub fn entity(name: &str) -> Option<char> {
    if let Some(n) = name.strip_prefix('#') {
        let code = match n.strip_prefix(['x', 'X']) {
            Some(h) => u32::from_str_radix(h, 16),
            None => n.parse(),
        };
        // Numbers 128 to 159 mean Windows' characters, as in each browser.
        return match code.ok()? {
            c @ 0x80..=0x9f => Some(windows_1252(c as u8)),
            c => char::from_u32(c).filter(|c| *c != '\0'),
        };
    }
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "ndash" => '–',
        "mdash" => '—',
        "lsquo" => '‘',
        "rsquo" => '’',
        "sbquo" => '‚',
        "ldquo" => '“',
        "rdquo" => '”',
        "bdquo" => '„',
        "hellip" => '…',
        "bull" => '•',
        "trade" => '™',
        "euro" => '€',
        "zwnj" => '\u{200c}',
        "zwj" => '\u{200d}',
        "larr" => '←',
        "thinsp" => '\u{2009}',
        "ensp" => '\u{2002}',
        "emsp" => '\u{2003}',
        "dagger" => '†',
        "Dagger" => '‡',
        "permil" => '‰',
        "prime" => '′',
        "Prime" => '″',
        "lsaquo" => '‹',
        "rsaquo" => '›',
        "OElig" => 'Œ',
        "oelig" => 'œ',
        "Scaron" => 'Š',
        "scaron" => 'š',
        "Yuml" => 'Ÿ',
        "fnof" => 'ƒ',
        "infin" => '∞',
        "minus" => '−',
        "ne" => '≠',
        "le" => '≤',
        "ge" => '≥',
        "hearts" => '♥',
        "rarr" => '→',
        _ => {
            let at = LATIN.iter().position(|n| *n == name)?;
            char::from_u32(0xa0 + at as u32)?
        }
    })
}

/// A byte of Windows-1252, which is also what "ISO-8859-1" means on the web.
pub fn windows_1252(b: u8) -> char {
    const C1: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}',
        'ž', 'Ÿ',
    ];
    match b {
        0x80..=0x9f => C1[usize::from(b - 0x80)],
        _ => char::from(b),
    }
}

/// Each `&name;` as its character. One that nobody knows stays as it is.
pub fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        // The longest name we know is "Ccedil" and the like; a number has at most 8.
        let known = rest.as_bytes()[1..]
            .iter()
            .take(10)
            .position(|b| *b == b';')
            .and_then(|e| Some((entity(rest.get(1..=e)?)?, e)));
        let used = match known {
            Some((c, e)) => {
                out.push(c);
                e + 2
            }
            // The one that people forget to close.
            None if rest.starts_with("&nbsp") => {
                out.push('\u{a0}');
                5
            }
            None => {
                out.push('&');
                1
            }
        };
        rest = &rest[used..];
    }
    out.push_str(rest);
    out
}

/// Characters that a page must not get from a stranger: control characters, and the ones that turn
/// the direction of the text around them.
pub(crate) fn harmless(c: char) -> bool {
    (!c.is_control() || matches!(c, '\n' | '\t'))
        && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
}

/// One line of text, for a title or a name: no tags, no line breaks, no more than `max` bytes.
pub fn plain(s: &str, max: usize) -> String {
    let mut out = String::new();
    for p in Pieces::new(s) {
        match p {
            Piece::Text(t) => out.push_str(&unescape(t)),
            Piece::Tag(n, _, _) if is_block(&n) || n == "br" => out.push(' '),
            Piece::Tag(..) => {}
        }
        if out.len() > max.saturating_mul(4) {
            break;
        }
    }
    out.retain(|c| harmless(c) || c.is_whitespace());
    let mut out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    crate::cut(&mut out, max);
    out
}

fn is_block(name: &str) -> bool {
    matches!(
        name,
        "p" | "div"
            | "li"
            | "ul"
            | "ol"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "blockquote"
            | "pre"
            | "hr"
            | "table"
            | "tr"
            | "td"
            | "th"
            | "section"
            | "article"
            | "header"
            | "footer"
            | "dl"
            | "dt"
            | "dd"
    )
}

fn push_escaped(out: &mut String, s: &str) {
    for c in s.chars().filter(|c| harmless(*c)) {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
}

/// `rel`: the other site learns nothing about us, and gets no window of ours.
fn open_link(out: &mut String, address: &str) {
    out.push_str("<a href=\"");
    push_escaped(out, address);
    out.push_str("\" rel=\"noopener noreferrer nofollow\" target=\"_blank\">");
}

/// The HTML that is being written: finished blocks, and the one that is open.
#[derive(Default)]
struct Page {
    out: String,
    line: String,
    /// The open block has a word, not only spaces and breaks.
    words: bool,
    item: bool,
    in_list: bool,
    /// The link that is open: where it began in the line, and where its words began.
    link: Option<(usize, usize)>,
}

impl Page {
    fn text(&mut self, s: &str) {
        self.words |= s.contains(|c: char| !c.is_whitespace() && harmless(c));
        push_escaped(&mut self.line, s);
    }

    /// Text in which a bare address becomes a link.
    fn text_with_links(&mut self, s: &str) {
        let mut rest = s;
        while let Some(i) = rest.find("http") {
            if !rest[i + 4..].starts_with("://") && !rest[i + 4..].starts_with("s://") {
                self.text(&rest[..i + 4]);
                rest = &rest[i + 4..];
                continue;
            }
            let end = rest[i..]
                .find(|c: char| {
                    c.is_whitespace()
                        || !harmless(c)
                        || matches!(
                            c,
                            '<' | '>' | '"' | '“' | '”' | '«' | '»' | '。' | '，' | '\u{200b}'
                        )
                })
                .map_or(rest.len(), |e| i + e);
            // The full stop after an address belongs to the sentence, and so does `)` without `(`.
            let mut at = rest[i..end].trim_end_matches(['.', ',', ';', ':', '!', '?', '\'']);
            if at.ends_with(')') && !at.contains('(') {
                at = at.trim_end_matches([')', '.', ',']);
            }
            self.text(&rest[..i]);
            match web_address(at) {
                Some(address) => {
                    self.words = true;
                    open_link(&mut self.line, &address);
                    push_escaped(&mut self.line, at);
                    self.line.push_str("</a>");
                }
                None => self.text(at),
            }
            rest = &rest[i + at.len()..];
        }
        self.text(rest);
    }

    fn close_link(&mut self) {
        if let Some((began, words)) = self.link.take() {
            // A link around a picture has no words, and a screen reader would find nothing in it.
            if self.line[words..].replace("<br>", "").trim().is_empty() {
                self.line.replace_range(began..words, "");
            } else {
                self.line.push_str("</a>");
            }
        }
    }

    /// Ends the open block. The next one is an item of a list if `item`.
    fn block(&mut self, item: bool) {
        self.close_link();
        let line = std::mem::take(&mut self.line);
        if std::mem::take(&mut self.words) {
            let mut line = line.trim();
            while let Some(l) = line
                .strip_suffix("<br>")
                .or_else(|| line.strip_prefix("<br>"))
            {
                line = l.trim();
            }
            if self.item != self.in_list {
                self.out.push_str(if self.item { "<ul>" } else { "</ul>" });
                self.in_list = self.item;
            }
            let (open, close) = if self.item {
                ("<li>", "</li>")
            } else {
                ("<p>", "</p>")
            };
            self.out.extend([open, line, close]);
        }
        self.item = item;
    }

    fn end(mut self) -> String {
        self.block(false);
        if self.in_list {
            self.out.push_str("</ul>");
        }
        self.out
    }
}

/// The notes of an episode as new HTML: `<p>`, `<ul>`, `<li>`, `<br>` and `<a>` only, always closed.
/// It takes HTML, or plain text with line breaks.
pub fn clean(s: &str) -> String {
    let mut page = Page::default();
    let pieces = Pieces::new(s);
    if !s.match_indices('<').any(|(i, _)| pieces.opens(&s[i..])) {
        let text = unescape(s).replace("\r\n", "\n");
        for line in text.split('\n') {
            match line.trim() {
                "" => page.block(false),
                l => {
                    if page.words {
                        page.line.push_str("<br>");
                    }
                    page.text_with_links(l);
                }
            }
        }
        return page.end();
    }
    for p in Pieces::new(s) {
        match p {
            Piece::Text(t) if page.link.is_some() => page.text(&unescape(t)),
            Piece::Text(t) => page.text_with_links(&unescape(t)),
            Piece::Tag(n, _, _) if n == "br" => page.line.push_str("<br>"),
            Piece::Tag(n, false, inside) if n == "a" => {
                page.close_link();
                if let Some(at) = href(inside) {
                    let began = page.line.len();
                    open_link(&mut page.line, &at);
                    page.link = Some((began, page.line.len()));
                }
            }
            Piece::Tag(n, true, _) if n == "a" => page.close_link(),
            Piece::Tag(n, closes, _) if n == "li" => page.block(!closes),
            // A paragraph inside an item stays in the item. The end of the list ends it.
            Piece::Tag(n, _, _)
                if page.item && is_block(&n) && !matches!(n.as_str(), "ul" | "ol") =>
            {
                if page.words {
                    page.line.push_str("<br>");
                }
            }
            Piece::Tag(n, _, _) if is_block(&n) => page.block(false),
            Piece::Tag(..) => {}
        }
    }
    page.end()
}
