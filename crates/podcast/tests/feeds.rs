//! Feeds as publishers write them (with made-up words), and feeds that want to do harm.

use n3xu5_podcast::notes::{clean, plain, unescape};
use n3xu5_podcast::{
    Bad, Feed, Kind, chapters, dates, episode_id, parse, show_id, transcript, web_address,
};

fn read(s: &str) -> Feed {
    parse(s.as_bytes()).unwrap()
}

/// A feed with `inside` as the only thing in its channel.
fn channel(inside: &str) -> Result<Feed, Bad> {
    let head = r#"<?xml version="1.0" encoding="UTF-8"?><rss version="2.0" xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd" xmlns:podcast="https://podcastindex.org/namespace/1.0" xmlns:content="http://purl.org/rss/1.0/modules/content/"><channel>"#;
    parse(format!("{head}{inside}</channel></rss>").as_bytes())
}

/// The one episode of such a feed, with a sound.
fn item(inside: &str) -> n3xu5_podcast::Episode {
    let sound = r#"<enclosure url="https://cdn.example/1.mp3" type="audio/mpeg" length="9"/>"#;
    let mut f = channel(&format!("<item>{sound}{inside}</item>")).unwrap();
    assert_eq!(f.episodes.len(), 1);
    f.episodes.remove(0)
}

const FULL: &str = include_str!("feeds/full.xml");

#[test]
fn a_full_feed_gives_all_that_a_page_shows() {
    let f = read(FULL);
    assert_eq!(f.title, "Night Trams & Other Maps");
    assert_eq!(f.author, "Ada Example");
    assert_eq!(f.notes, "<p>A show about maps.</p><p>Two a week.</p>");
    assert_eq!(f.language.as_deref(), Some("en-gb"));
    assert_eq!(f.link.as_deref(), Some("https://trams.example/"));
    assert_eq!(f.image.as_deref(), Some("https://trams.example/big.jpg"));
    assert_eq!(
        f.guid.as_deref(),
        Some("917393E3-1B1E-5CEF-ACE4-EDAA54E1F810")
    );
    assert_eq!(
        (f.explicit, f.serial, f.block, f.cut),
        (false, false, false, false)
    );
    assert_eq!(f.ttl, Some(120));
    assert_eq!(f.support.len(), 1);
    assert_eq!(f.support[0].address, "https://trams.example/give");
    assert_eq!(f.support[0].text, "Buy us a ticket");
    assert_eq!(
        (f.people[0].name.as_str(), f.people[0].role.as_str()),
        ("Ada Example", "host")
    );

    // The post without a sound and the PDF are not episodes. The newest comes first.
    let titles: Vec<_> = f.episodes.iter().map(|e| e.title.as_str()).collect();
    assert_eq!(titles, ["The last stop", "A trailer"]);
    let e = &f.episodes[0];
    assert_eq!(e.guid, "trams-2");
    assert_eq!(e.published, Some(1_798_650_000)); // Wed, 30 Dec 2026 12:00:00 -0500
    assert_eq!(e.duration, Some(3725));
    assert_eq!((e.season, e.number, e.kind), (Some(2), Some(7), Kind::Full));
    assert!(e.explicit);
    assert_eq!(
        e.notes,
        "<p>We ride <a href=\"https://trams.example/7\" rel=\"noopener noreferrer nofollow\" target=\"_blank\">line 7</a>.</p>"
    );
    assert_eq!(e.sound.address, "https://cdn.example/2.mp3?a=1&b=2");
    assert_eq!(
        (e.sound.mime.as_str(), e.sound.bytes),
        ("audio/mpeg", Some(59_600_123))
    );
    assert_eq!(e.chapters.as_deref(), Some("https://trams.example/2.json"));
    assert_eq!(e.transcripts[0].mime, "text/vtt");
    assert_eq!(e.transcripts[0].language.as_deref(), Some("en"));
    assert_eq!(e.people[0].role, "guest");
    assert_eq!(e.people[0].link.as_deref(), Some("https://bo.example/"));
    let t = &f.episodes[1];
    assert_eq!(
        (t.kind, t.sound.is_video(), t.guid.as_str()),
        (Kind::Trailer, true, "https://cdn.example/t.mp4")
    );
}

#[test]
fn a_very_small_feed_is_a_feed() {
    let f = read("<rss><channel></channel></rss>");
    assert_eq!((f.title.as_str(), f.episodes.len()), ("(no title)", 0));
    // As a page keeps it, and back.
    let f = read(FULL);
    let json = serde_json::to_string(&f).unwrap();
    assert_eq!(serde_json::from_str::<Feed>(&json).unwrap(), f);
}

#[test]
fn names_count_by_what_they_stand_for() {
    // A prefix of their own for Apple's names, and an old address for Podcasting 2.0's.
    let f = read(
        r#"<rss xmlns:x="HTTP://www.itunes.com/dtds/podcast-1.0.dtd" xmlns:p="https://github.com/Podcastindex-org/podcast-namespace/blob/main/docs/1.0.md" xmlns:itunes="http://other.example/">
        <channel><x:author>Ada</x:author><itunes:author>Eve</itunes:author><p:block>yes</p:block></channel></rss>"#,
    );
    assert_eq!((f.author.as_str(), f.block), ("Ada", true));
    // A feed that forgot to say what the prefix is.
    let f = read("<rss><channel><itunes:author>Ada</itunes:author></channel></rss>");
    assert_eq!(f.author, "Ada");
    // `media:title` and `atom:link` are not the title and the link.
    let f = read(
        r#"<rss xmlns:media="m" xmlns:atom="a"><channel><title>A</title><media:title>B</media:title><link>https://a.example/</link><atom:link href="https://b.example/"/></channel></rss>"#,
    );
    assert_eq!(
        (f.title.as_str(), f.link.as_deref()),
        ("A", Some("https://a.example/"))
    );
}

#[test]
fn feeds_that_are_a_little_wrong_are_read() {
    // All of RSS in a namespace of its own.
    let f = read(
        r#"<rss xmlns="http://backend.userland.com/rss2" xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd"><channel><title>A</title><itunes:author>B</itunes:author>
        <item><enclosure url="https://a.example/1.mp3" type="audio/mpeg"/></item></channel></rss>"#,
    );
    assert_eq!(
        (f.title.as_str(), f.author.as_str(), f.episodes.len()),
        ("A", "B", 1)
    );
    // What a host adds after the end, also if it is broken.
    for after in [
        "<br /><b>Warning</b>: x",
        "<script>if (a < b) {}</script>",
        "<rss><channel><title>C</title></channel></rss>",
        "<",
        "\0",
        "</x>",
    ] {
        let f = read(&format!(
            "<rss><channel><title>A</title></channel></rss>\n{after}"
        ));
        assert_eq!(f.title, "A", "{after}");
    }
    // An empty element does not take a value away.
    let f = channel(r#"<title>A</title><title/><itunes:author>B</itunes:author><itunes:author></itunes:author><itunes:image href="https://a.example/i.png"/><itunes:image/>"#).unwrap();
    assert_eq!(
        (f.title.as_str(), f.author.as_str(), f.image.is_some()),
        ("A", "B", true)
    );
    let e = item(
        r#"<title>A</title><title/><itunes:image href="https://a.example/i.png"/><itunes:image/><description>x</description><description/>"#,
    );
    assert_eq!(
        (e.title.as_str(), e.notes.as_str(), e.image.is_some()),
        ("A", "<p>x</p>", true)
    );
    // The author without the address.
    for (x, want) in [
        ("ada@a.example (Ada Example)", "Ada Example"),
        ("ada@a.example", ""),
        ("Ada", "Ada"),
    ] {
        assert_eq!(
            channel(&format!("<managingEditor>{x}</managingEditor>"))
                .unwrap()
                .author,
            want
        );
    }
}

#[test]
fn one_guid_for_many_episodes_names_none_of_them() {
    let it = |guid: &str, n: u32| {
        format!(
            "<item><guid>{guid}</guid><enclosure url=\"https://a.example/{n}.mp3\" type=\"audio/mpeg\"/></item>"
        )
    };
    let f = channel(&[it("same", 1), it("own", 2), it("same", 3)].concat()).unwrap();
    let guids: Vec<_> = f.episodes.iter().map(|e| e.guid.as_str()).collect();
    assert_eq!(
        guids,
        ["https://a.example/1.mp3", "own", "https://a.example/3.mp3"]
    );
}

/// Each name that an element declares costs time for all that is inside it.
#[test]
fn an_element_declares_only_so_many_names() {
    let with = |n: usize| {
        let names: String = (0..n).map(|i| format!(" xmlns:a{i}='x'")).collect();
        channel(&format!("<x{names}/>")).map(|_| ())
    };
    assert_eq!((with(60), with(70)), (Ok(()), Err(Bad::Xml)));
}

#[test]
fn block_is_for_all_apps_or_for_us() {
    for (x, blocked) in [
        ("<podcast:block>yes</podcast:block>", true),
        ("<podcast:block>no</podcast:block>", false),
        (r#"<podcast:block id="other">yes</podcast:block>"#, false),
        (
            r#"<podcast:block>yes</podcast:block><podcast:block id="other">no</podcast:block>"#,
            true,
        ),
        (r#"<podcast:block id="n3xu5">yes</podcast:block>"#, true),
        // Apple's own, which is only about Apple's list.
        ("<itunes:block>yes</itunes:block>", false),
    ] {
        assert_eq!(channel(x).unwrap().block, blocked, "{x}");
    }
}

#[test]
fn titles_are_one_line_of_words() {
    for (x, want) in [
        ("AT&amp;T", "AT&T"),
        ("AT&T & Co", "AT&T & Co"),             // nobody escaped it
        ("Tom &amp;amp; Jerry", "Tom & Jerry"), // escaped two times
        ("<![CDATA[&eacute;t&eacute; <b>one</b>]]>", "été one"),
        ("&lt;script&gt;alert(1)&lt;/script&gt;x", "x"),
        ("a &lt; b", "a < b"),
        ("  one\n\t two  ", "one two"),
        ("&#233;t&#233; &#x2014; &#150;", "été — –"),
        ("&nope; &#0; &#xD800;", "&nope; &#0; &#xD800;"),
        ("abc\u{202e}fed\u{2066}", "abcfed"), // turns the direction of the text after it
        ("<b>bold</b> plain", "bold plain"),
        ("Is x&lt;y a rule? Yes", "Is x<y a rule? Yes"),
        ("vector&lt;int&gt;", "vector<int>"),
        (
            "one&amp;nbsp;two&amp;nbsp three &amp;dagger;&amp;OElig;",
            "one two three †Œ",
        ),
    ] {
        let f = channel(&format!("<title>{x}</title>")).unwrap();
        assert_eq!(f.title.trim(), want, "{x}");
    }
    assert_eq!(
        plain(&"é".repeat(600), 501).len(),
        500,
        "never inside a letter"
    );
}

#[test]
fn the_best_notes_win() {
    let e = item("<description>short</description><itunes:summary>a longer text</itunes:summary>");
    assert_eq!(e.notes, "<p>a longer text</p>");
    let e = item(
        "<content:encoded><![CDATA[<p>all</p>]]></content:encoded><description>much longer than all</description>",
    );
    assert_eq!(e.notes, "<p>all</p>");
    let e = item(
        "<description>one &lt;b&gt;two&lt;/b&gt;</description><content:encoded> </content:encoded>",
    );
    assert_eq!(e.notes, "<p>one two</p>");
    // HTML that nobody escaped.
    let e = item("<description>one <p>two <b>three</b></p></description><title>T</title>");
    assert_eq!(
        (e.notes.as_str(), e.title.as_str()),
        ("<p>one  two  three</p>", "T")
    );
}

#[test]
fn sounds_are_found_by_type_or_by_name() {
    let of = |attrs: &str| {
        let f = channel(&format!("<item><enclosure {attrs}/></item>")).unwrap();
        f.episodes.into_iter().next().map(|e| e.sound.mime)
    };
    let some = |s: &str| Some(s.to_string());
    assert_eq!(
        of(r#"url="https://a.example/x" type="audio/mpeg""#),
        some("audio/mpeg")
    );
    assert_eq!(
        of(r#"url="https://a.example/x" type="Audio/MPEG; charset=x""#),
        some("audio/mpeg")
    );
    assert_eq!(
        of(r#"url="https://a.example/x.MP3?t=1" type="application/octet-stream""#),
        some("audio/mpeg")
    );
    assert_eq!(of(r#"url="https://a.example/x.m4a""#), some("audio/mp4"));
    assert_eq!(
        of(r#"url="https://a.example/x.pdf" type="application/pdf""#),
        None
    );
    assert_eq!(
        of(r#"url="https://a.example/x.html" type="text/html""#),
        None
    );
    assert_eq!(
        of("url=\"https://a.example/x.mp3\" type=\"audio/mpeg&#13;&#10;x: y\""),
        some("audio/mpeg")
    );
    assert_eq!(
        of(r#"url="javascript:alert(1)//x.mp3" type="audio/mpeg""#),
        None
    );
    assert_eq!(of(r#"url="/x.mp3" type="audio/mpeg""#), None);
    assert_eq!(of(r#"type="audio/mpeg""#), None);
    // The first one that we can play counts.
    let two = r#"<item><enclosure url="https://a.example/x.pdf" type="application/pdf"/><enclosure url="https://a.example/x.mp3" type="audio/mpeg"/><enclosure url="https://a.example/y.mp3" type="audio/mpeg"/></item>"#;
    let f = channel(two).unwrap();
    assert_eq!(f.episodes[0].sound.address, "https://a.example/x.mp3");
}

#[test]
fn episodes_come_newest_first_and_undated_ones_keep_their_place() {
    let it = |n: &str, d: &str| {
        format!(
            r#"<item><title>{n}</title>{d}<enclosure url="https://a.example/{n}.mp3" type="audio/mpeg"/></item>"#
        )
    };
    let d = |day: u32| format!("<pubDate>{day} Dec 2026 00:00:00 GMT</pubDate>");
    let f =
        channel(&[it("a", &d(1)), it("b", ""), it("c", &d(9)), it("d", &d(1))].concat()).unwrap();
    let t: Vec<_> = f.episodes.iter().map(|e| e.title.as_str()).collect();
    assert_eq!(t, ["c", "a", "b", "d"]);
}

#[test]
fn dates_in_the_forms_that_feeds_use() {
    let noon = 1_798_632_000; // 2026-12-30T12:00:00Z
    for s in [
        "Wed, 30 Dec 2026 12:00:00 GMT",
        "Wed, 30 Dec 2026 12:00:00 +0000",
        "Wed,30 Dec 2026 07:00:00 -0500",
        "wed, 30 december 2026 07:00:00 EST",
        "30 Dec 2026 12:00 Z",
        "30 Dec 26 12:00:00 UT",
        "Wed, 30 Dec 2026 17:30:00 +05:30",
        "2026-12-30T12:00:00Z",
        "2026-12-30T07:00:00.123-05:00",
        "2026-12-30 12:00:00",
        " Wed, 30 Dec 2026 12:00:00 GMT\n",
        "Wed, 30 Dec 2026 12:00:00+0000",
        "Wed, 30 Dec 2026 12:00:00 +00",
        "Wed, 30 Dec 2026 17:30:00 +5:30",
        "Wed, 30 Dec 2026 14:00:00 CEST",
        "Wed, 30 Dec 2026 14:00:00 GMT+2",
        "Wed, 30 Dec 2026 07:00:00 AM EST",
        "Wed, 30 Dec 2026 12:00:00 PM",
        "2026-12-30 12:00:00 UTC",
        "2026-12-30 12:00",
    ] {
        assert_eq!(dates::published(s), Some(noon), "{s}");
    }
    assert_eq!(
        dates::published("30 Dec 2026 01:00:00 PM"),
        Some(noon + 3600)
    );
    assert_eq!(
        dates::published("30 Dec 2026 12:00:00 AM"),
        Some(noon - 12 * 3600)
    );
    assert_eq!(dates::published("2026-12-30"), Some(noon - 12 * 3600));
    assert_eq!(dates::published("1 Jan 1970 00:00:00 GMT"), Some(0));
    assert_eq!(
        dates::published("29 Feb 2024 00:00:00 GMT"),
        Some(1_709_164_800)
    );
    assert_eq!(
        dates::published("31 Dec 99 00:00:00 GMT"),
        Some(946_598_400)
    );
    for s in [
        "",
        "x",
        "Wed,",
        "30 Dec",
        "30 Foo 2026 12:00:00 GMT",
        "30 ebm 2026",
        "31 Feb 2026 12:00:00 GMT",
        "29 Feb 2026",
        "0 Dec 2026",
        "30 Dec 2026 25:00:00 GMT",
        "30 Dec 2026 12:00:00 -5x00",
        "30 Dec 2026 12:00:00 +9900",
        "30 Dec 99999999999999999999 12:00",
        "2026-13-01",
        "2026-1",
        "-1 Dec 2026",
        "30 Dec 2026 1:2:3:4",
        "30 é Dec 2026",
    ] {
        assert_eq!(dates::published(s), None, "{s}");
    }
}

#[test]
fn lengths_in_the_forms_that_feeds_use() {
    for (s, want) in [
        ("3725", Some(3725)),
        ("62:05", Some(3725)),
        ("1:02:05", Some(3725)),
        ("01:02:05.400", Some(3725)),
        (" 90 ", Some(90)),
        ("0", None),
        ("00:00:00", None),
        ("", None),
        ("an hour", None),
        ("-5", None),
        ("1:2:3:4", None),
        ("99999999999", None),
        ("9999999", None),
    ] {
        assert_eq!(dates::duration(s), want, "{s}");
    }
}

const A: &str = "\" rel=\"noopener noreferrer nofollow\" target=\"_blank\">";

#[test]
fn notes_keep_words_paragraphs_lists_and_links() {
    let link = |to: &str, words: &str| format!("<a href=\"{to}{A}{words}</a>");
    for (x, want) in [
        ("<p>one</p><p>two</p>", "<p>one</p><p>two</p>".to_string()),
        ("one<br/>two<BR>three", "<p>one<br>two<br>three</p>".into()),
        ("<br><br>one<br>", "<p>one</p>".into()),
        ("<h2>Head</h2>text", "<p>Head</p><p>text</p>".into()),
        (
            "<ul><li>a</li><li><p>b</p></li></ul>c",
            "<ul><li>a</li><li>b</li></ul><p>c</p>".into(),
        ),
        ("<li>a", "<ul><li>a</li></ul>".into()),
        ("<div><div>deep</div></div>", "<p>deep</p>".into()),
        ("<p></p><p> </p><p>&nbsp;</p>", String::new()),
        ("<b>bold</b> and <i>not</i>", "<p>bold and not</p>".into()),
        (
            "<a href='https://a.example/?x=1&amp;y=2'>go</a>",
            format!("<p>{}</p>", link("https://a.example/?x=1&amp;y=2", "go")),
        ),
        (
            "<a class=x href=https://a.example/>go</a>",
            format!("<p>{}</p>", link("https://a.example/", "go")),
        ),
        // The address of a link is text too: it does not become a second link inside it.
        (
            "<a href=\"https://a.example/\">https://a.example/</a>",
            format!(
                "<p>{}</p>",
                link("https://a.example/", "https://a.example/")
            ),
        ),
        (
            "<p><a href=\"https://a.example/\">never closed</p>x",
            format!(
                "<p>{}</p><p>x</p>",
                link("https://a.example/", "never closed")
            ),
        ),
        // Plain text.
        ("one\ntwo\n\nthree", "<p>one<br>two</p><p>three</p>".into()),
        ("1 < 2 & 3 > 2", "<p>1 &lt; 2 &amp; 3 &gt; 2</p>".into()),
        (
            "see https://a.example/x. (or http://b.example/)",
            format!(
                "<p>see {}. (or {})</p>",
                link("https://a.example/x", "https://a.example/x"),
                link("http://b.example/", "http://b.example/")
            ),
        ),
        (
            "https://en.example/A_(b)",
            format!(
                "<p>{}</p>",
                link("https://en.example/A_(b)", "https://en.example/A_(b)")
            ),
        ),
        ("https:// http://", "<p>https:// http://</p>".into()),
        ("", String::new()),
        // What only looks like a tag is text, and its lines stay.
        (
            "Use vector<int>\nif a<b & c",
            "<p>Use vector&lt;int&gt;<br>if a&lt;b &amp; c</p>".into(),
        ),
        ("me <me@a.example>", "<p>me &lt;me@a.example&gt;</p>".into()),
        (
            "See <https://a.example/x>\n\nnext",
            format!(
                "<p>See &lt;{}&gt;</p><p>next</p>",
                link("https://a.example/x", "https://a.example/x")
            ),
        ),
        ("<o:p>office</o:p>", "<p>office</p>".into()),
        // Signs that come after an address in a text.
        (
            "“https://a.example/x” https://a.example/y\u{200b}",
            format!(
                "<p>“{}” {}\u{200b}</p>",
                link("https://a.example/x", "https://a.example/x"),
                link("https://a.example/y", "https://a.example/y")
            ),
        ),
        // A link around a picture has no words.
        (
            "a <a href=\"https://a.example/\"><img src=x></a>b",
            "<p>a b</p>".into(),
        ),
        (
            "<ul><li><div>a</div></li><li>b<p>c</p></li></ul>d",
            "<ul><li>a</li><li>b<br>c</li></ul><p>d</p>".into(),
        ),
        (
            "<ul><li>a</ul><p>b</p>",
            "<ul><li>a</li></ul><p>b</p>".into(),
        ),
        // Turned text and control characters do not come out.
        ("a\u{202e}b\u{2066}c\u{feff}\u{1}d", "<p>abcd</p>".into()),
    ] {
        assert_eq!(clean(x), want, "{x}");
    }
}

/// Every tag that comes out is one of ours, whole. This is what keeps a feed's HTML off the page.
fn only_our_html(html: &str) {
    let mut rest = html;
    let mut open: Vec<&str> = Vec::new();
    while let Some(i) = rest.find('<') {
        assert!(
            !rest[..i].contains(['>', '"', '\'']),
            "loose signs in {html}"
        );
        rest = &rest[i..];
        let tag = &rest[..=rest.find('>').unwrap()];
        rest = &rest[tag.len()..];
        if let Some(name) = tag.strip_prefix("</") {
            assert_eq!(open.pop(), Some(name.trim_end_matches('>')), "{html}");
        } else if let Some(a) = tag.strip_prefix("<a href=\"") {
            let to = a.strip_suffix(A).unwrap_or_else(|| panic!("{tag}"));
            assert!(
                to.starts_with("http://") || to.starts_with("https://"),
                "{tag}"
            );
            assert!(!to.contains(['"', '\'', '<', '>', ' ']), "{tag}");
            open.push("a");
        } else if tag != "<br>" {
            assert!(["<p>", "<ul>", "<li>"].contains(&tag), "{tag} in {html}");
            open.push(&tag[1..tag.len() - 1]);
        }
    }
    assert!(open.is_empty(), "{open:?} open in {html}");
}

#[test]
fn hostile_notes_come_out_as_words() {
    for x in [
        "<script>alert(1)</script>",
        "<SCRIPT SRC=//evil.example/x.js></SCRIPT >after",
        "<script>never closed",
        "<img src=x onerror=alert(1)>",
        "<a href=\"javascript:alert(1)\">x</a>",
        "<a href=\" java\nscript:alert(1)\">x</a>",
        "<a href=\"&#106;avascript:alert(1)\">x</a>",
        "<a href=\"data:text/html,<script>alert(1)</script>\">x</a>",
        "<a href=\"https://a.example/\" onclick=\"alert(1)\">x</a>",
        "<a href='https://a.example/\"onmouseover=\"alert(1)'>x</a>",
        "<a href=\"https://a.example/'><script>alert(1)</script>\">x</a>",
        "<a title=\"href=https://evil.example/\" href=\"https://a.example/\">x</a>",
        "<style>body{display:none}</style>text",
        "<iframe srcdoc=\"<script>alert(1)</script>\"></iframe>",
        "<svg><script>alert(1)</script></svg>",
        "<svg/onload=alert(1)>",
        "<math><mi//xlink:href=\"data:x,<script>alert(4)</script>\">",
        "<!--><script>alert(1)</script>-->",
        "<!-- <p> --><p>x",
        "<![CDATA[<script>alert(1)</script>]]>",
        "<p title=\">\"><b>x",
        "<<script>script>alert(1)<</script>/script>",
        "&lt;script&gt;alert(1)&lt;/script&gt;",
        "&amp;lt;script&amp;gt;",
        "https://a.example/\"onmouseover=alert(1)",
        "https://a.example/<script>",
        "</p></div></body></html><h1>x",
        "<a href=\"https://a.example/\"><a href=\"https://b.example/\"><p><li><a>x",
        "<",
        "<a",
        "<a href",
        "<a href=",
        "<a href=\"",
        "</",
        "<!",
        "<!--",
        "&",
        "&#",
        "&#x;",
        "&#99999999999;",
        "\0<p\0>x\0",
        "é<é>é&é;é",
        "<p>\u{202e}x</p>",
    ] {
        let out = clean(x);
        only_our_html(&out);
        assert!(!out.contains("evil.example"), "{x} gave {out}");
        plain(x, 100);
        unescape(x);
    }
    assert_eq!(clean("<script>a</script>b"), "<p>b</p>");
    assert_eq!(
        clean("&lt;b&gt;"),
        "<p>&lt;b&gt;</p>",
        "escaped text stays text"
    );
}

/// Random pieces of markup, the same ones on each run.
#[test]
fn no_mix_of_pieces_gets_out_or_stops_the_reader() {
    let bits = [
        "<",
        ">",
        "/",
        "\"",
        "'",
        "=",
        " ",
        "a",
        "p",
        "li",
        "ul",
        "br",
        "<a href=\"https://a.example/",
        "\">",
        "</a>",
        "<p>",
        "</p>",
        "<li>",
        "</li>",
        "<ul>",
        "<!--",
        "-->",
        "&",
        ";",
        "&lt;",
        "&quot;",
        "#",
        "script",
        "<script>",
        "</script>",
        "é",
        "\n",
        "http://b.example/",
        "<![CDATA[",
        "]]>",
        "<br>",
        "<item>",
        "</item>",
        "<title>",
        "</title>",
        "\u{202e}",
        "<enclosure url=\"https://a.example/1.mp3\" type=\"audio/mpeg\"/>",
        "<description>",
        "</description>",
        "\0",
    ];
    let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
    for _ in 0..20_000 {
        let mut s = String::new();
        for _ in 0..1 + x % 24 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            s.push_str(bits[(x >> 32) as usize % bits.len()]);
        }
        only_our_html(&clean(&s));
        if let Ok(f) = channel(&s) {
            f.episodes.iter().for_each(|e| only_our_html(&e.notes));
        }
        let _ = transcript::parse(&s);
        let _ = chapters::parse(s.as_bytes());
        let _ = dates::published(&s);
    }
}

#[test]
fn a_file_that_is_no_feed_says_so() {
    for x in [
        "",
        "   ",
        "hello",
        "{\"a\":1}",
        "<!DOCTYPE html><html><body>x</body></html>",
        "<html><body>x</body></html>",
        "<feed xmlns=\"http://www.w3.org/2005/Atom\"></feed>",
        "<rss version=\"2.0\"></rss>",
        "<rss><item></item></rss>",
        // Entities that open files or grow: the document type alone ends it.
        "<?xml version=\"1.0\"?><!DOCTYPE rss [<!ENTITY x SYSTEM \"file:///etc/passwd\">]><rss><channel><title>&x;</title></channel></rss>",
    ] {
        let got = parse(x.as_bytes())
            .err()
            .map(|e| matches!(e, Bad::NotAFeed | Bad::Read));
        assert_eq!(got, Some(true), "{x}");
    }
    assert_eq!(parse(&b"<!DOCTYPE html>"[..]).unwrap_err(), Bad::NotAFeed);
}

#[test]
fn a_broken_feed_is_an_error_at_each_length() {
    for end in 0..FULL.trim_end().len() - 1 {
        if FULL.is_char_boundary(end) {
            assert!(parse(&FULL.as_bytes()[..end]).is_err(), "cut at {end}");
        }
    }
    assert_eq!(channel("<title>a</link>").unwrap_err(), Bad::Xml);
    assert_eq!(channel("<item></channel>").unwrap_err(), Bad::Xml);
    let deep = |n: usize| channel(&format!("{}{}", "<a>".repeat(n), "</a>".repeat(n)));
    assert!(deep(30).is_ok());
    assert_eq!(deep(31).unwrap_err(), Bad::Xml);
    assert_eq!(deep(100_000).unwrap_err(), Bad::Xml);
    // An error of the connection is not an error of the feed.
    struct Breaks;
    impl std::io::Read for Breaks {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::ConnectionReset.into())
        }
    }
    let start = &b"<rss><channel>"[..];
    let broken = std::io::BufReader::new(std::io::Read::chain(start, Breaks));
    assert_eq!(parse(broken).unwrap_err(), Bad::Read);
}

#[test]
fn letters_of_old_feeds() {
    let old = |name: &str, b: &[u8]| {
        let head = format!("<?xml version=\"1.0\" encoding=\"{name}\"?><rss><channel><title>");
        parse(&[head.as_bytes(), b, b"</title></channel></rss>"].concat()[..]).map(|f| f.title)
    };
    assert_eq!(old("ISO-8859-1", b"\xe9t\xe9 \x96 x").unwrap(), "été – x");
    assert_eq!(old("windows-1252", b"\x80 5").unwrap(), "€ 5");
    assert_eq!(old("utf-8", "Café".as_bytes()).unwrap(), "Café");
    // The largest text in the letters that grow most.
    assert!(old("windows-1252", &vec![0x80; 1 << 20]).unwrap().len() <= 500);
    // Wrong bytes cost those letters, not the show.
    assert_eq!(old("UTF-8", b"\xe9t\xe9!").unwrap(), "\u{fffd}t\u{fffd}!");
    assert_eq!(old("shift_jis", b"x").unwrap_err(), Bad::Letters);
    let bom = [b"\xef\xbb\xbf".as_slice(), FULL.as_bytes()].concat();
    assert_eq!(parse(&bom[..]).unwrap(), read(FULL));
}

#[test]
fn large_things_are_cut() {
    let long = "x".repeat(1 << 20);
    let e = item(&format!(
        "<title>{long}</title><guid>{long}</guid><description>{long}</description>"
    ));
    assert_eq!((e.title.len(), e.guid.len()), (500, 2000));
    assert!(e.notes.len() < 140 << 10);
    let many = "<podcast:person>A</podcast:person><podcast:transcript url=\"https://a.example/\"/>"
        .repeat(500);
    let e = item(&many);
    assert_eq!((e.people.len(), e.transcripts.len()), (50, 50));

    // 300 episodes with 100 KB of notes each: the first 16 MiB stay, and the page can say so.
    let one = format!(
        "<item><enclosure url=\"https://a.example/1.mp3\" type=\"audio/mpeg\"/><description>{}</description></item>",
        "word ".repeat(20_000)
    );
    let f = channel(&one.repeat(300)).unwrap();
    assert!(
        f.cut && (100..200).contains(&f.episodes.len()),
        "{}",
        f.episodes.len()
    );
    // One item with a million attributes, and a million of empty elements.
    let wide: String = (0..200_000).map(|i| format!("a{i}=\"1\" ")).collect();
    assert!(channel(&format!("<x {wide}/>")).is_ok());
    assert!(channel(&"<x/>".repeat(1_000_000)).is_ok());
}

#[test]
fn addresses_are_http_or_https() {
    for ok in [
        "https://a.example/",
        " http://a.example/x y ",
        "HTTPS://A.example",
    ] {
        assert!(web_address(ok).is_some(), "{ok}");
    }
    for bad in [
        "",
        "a",
        "/x",
        "//a.example/",
        "javascript:alert(1)",
        "data:text/html,x",
        "file:///x",
        "ftp://a.example/",
        "blob:https://a.example/x",
        "https://",
    ] {
        assert_eq!(web_address(bad), None, "{bad}");
    }
    assert_eq!(
        web_address(&format!("https://a.example/{}", "x".repeat(5000))),
        None
    );
    assert_eq!(
        web_address(&format!("https://a.example/{}", "é".repeat(2000))),
        None,
        "too long once it is written out"
    );
    let once = web_address(&format!("https://a.example/{}", "é".repeat(500))).unwrap();
    assert_eq!(web_address(&once).as_ref(), Some(&once));
}

#[test]
fn chapters_are_read_and_ordered() {
    let j = br#"{"version":"1.2.0","chapters":[
        {"startTime":65.5,"title":"Two","url":"https://a.example/","img":"https://spy.example/x.png"},
        {"startTime":0,"title":"One <b>x</b>","url":"javascript:alert(1)"},
        {"startTime":70,"title":"picture only","toc":false},
        {"startTime":80},{"startTime":-1,"title":"before"},{"startTime":"9","title":"text"},{"title":"none"},7]}"#;
    let c = chapters::parse(j).unwrap();
    let got: Vec<_> = c
        .iter()
        .map(|c| (c.start, c.title.as_str(), c.link.as_deref()))
        .collect();
    assert_eq!(
        got,
        [
            (0.0, "One x", None),
            (65.5, "Two", Some("https://a.example/"))
        ]
    );
    assert!(!serde_json::to_string(&c).unwrap().contains("spy"));
    for bad in ["", "[]", "{}", "{\"chapters\":3}", "<html>"] {
        assert_eq!(chapters::parse(bad.as_bytes()), None, "{bad}");
    }
    let many = format!(
        "{{\"chapters\":[{}7]}}",
        "{\"startTime\":1,\"title\":\"a\",\"x\":[1,{}]},".repeat(3000)
    );
    assert_eq!(chapters::parse(many.as_bytes()).unwrap().len(), 1000);
    let deep = "[".repeat(100_000);
    assert_eq!(chapters::parse(deep.as_bytes()), None);
}

#[test]
fn transcripts_in_vtt_and_srt() {
    let vtt = "WEBVTT\n\nNOTE a note\n\nSTYLE\n::cue{color:red}\n\n1\n00:00.000 --> 00:02.000 align:start\n<v Ada Example>Hello &amp; welcome\n\n00:02.000 --> 00:03.000\n<v Ada Example>to the show.\n\n01:00:03.500 --> 01:00:04.000\n<v.loud Bo>Thanks <b>a lot</b>\n\n01:00:05.000 --> 01:00:06.000\n\n";
    let l = transcript::parse(vtt).unwrap();
    let got: Vec<_> = l
        .iter()
        .map(|l| (l.start, l.who.as_deref(), l.text.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            (0.0, Some("Ada Example"), "Hello & welcome to the show."),
            (3603.5, Some("Bo"), "Thanks a lot")
        ]
    );
    let srt = "\u{feff}1\r\n00:00:01,250 --> 00:00:02,000\r\nOne.\r\nTwo.\r\n\r\n2\r\n00:00:03,000 --> 00:00:04,000\r\nThree <script>x</script>\r\n";
    let l = transcript::parse(srt).unwrap();
    let got: Vec<_> = l.iter().map(|l| (l.start, l.text.as_str())).collect();
    assert_eq!(got, [(1.25, "One. Two."), (3.0, "Three")]);
    let of = |s: &str| {
        let l = transcript::parse(s).unwrap().into_iter();
        l.map(|l| (l.start, l.who.unwrap_or_default(), l.text))
            .collect::<Vec<_>>()
    };
    let line = |at: f64, who: &str, text: &str| (at, who.to_string(), text.to_string());
    // No empty line between cues, and a cue that ends with a number of its own.
    let tight = "1\n00:00:01,000 --> 00:00:02,000\nOne.\n2\n00:00:03,000 --> 00:00:04,000\nThe year 1999\n1999\n\n3\n00:00:05,000 --> 00:00:06,000\n3";
    assert_eq!(
        of(tight),
        [line(1.0, "", "One."), line(3.0, "", "The year 1999 1999 3")]
    );
    // Two people in one cue, times for each word, and a cue that names nobody.
    let two = "WEBVTT\n\n00:01.000 --> 00:02.000\n<v Ada>Yes <00:00:01.500><c>we</c> <00:00:01.700>can <v Bo>no\n\n00:03.000 --> 00:04.000\nmusic";
    assert_eq!(
        of(two),
        [
            line(1.0, "Ada", "Yes we can"),
            line(1.0, "Bo", "no"),
            line(3.0, "", "music")
        ]
    );
    let long = "00:01.000 --> 00:02.000\nx.\n\n".repeat(30_000);
    assert_eq!(of(&long).len(), 20_000);
    assert!(
        of(&format!(
            "00:01.000 --> 00:02.000\n{}",
            "word ".repeat(9000)
        ))[0]
            .2
            .len()
            <= 2000
    );
    for bad in [
        "",
        "<html>",
        "hello",
        "a --> b\nx",
        "1:2:3:4 --> 5\nx",
        "00:-1 --> 1\nx",
        "00:1e9 --> 1\nx",
    ] {
        assert_eq!(transcript::parse(bad), None, "{bad}");
    }
}

#[test]
fn names_of_shows_and_episodes_never_change() {
    // Lists of members hold these, sealed. A change here loses their places and favorites.
    let guid = "917393E3-1B1E-5CEF-ACE4-EDAA54E1F810";
    let show = show_id(Some(guid), "https://a.example/feed");
    assert_eq!(show, "917393e3-1b1e-5cef-ace4-edaa54e1f810");
    let by_address = show_id(None, "https://a.example/feed");
    assert_eq!(
        by_address,
        "ca58b75aa010fcf1b17da6a7758e66ab59b9b96bd4f762fbdbb0cce05d749559"
    );
    // However the address is written, and wherever its page would open.
    for same in [
        "https://A.example/feed",
        "https://a.example:443/feed",
        " https://a.example/feed#new ",
    ] {
        assert_eq!(show_id(None, same), by_address, "{same}");
    }
    assert_ne!(show_id(None, "https://a.example/feed?x"), by_address);
    for not_a_guid in [
        "",
        "1",
        "917393e3-1b1e-5cef-ace4-edaa54e1f81g",
        "../../../../../../../../../../etc/passwd",
    ] {
        assert_eq!(
            show_id(Some(not_a_guid), "https://a.example/feed"),
            by_address
        );
    }
    assert_eq!(episode_id(&show, "trams-2"), "294328dabc432746");
    assert_ne!(episode_id("a", "bc"), episode_id("ab", "c"));
}
