//! The index against files in the form of Podcast Index's (its columns, made-up shows), and files
//! that are damaged or want to do harm.

use super::*;

const NOW: i64 = 1_798_632_000;
const MANY: Limits = Limits {
    max_bytes: 1 << 30,
    min_free: 0,
    min_shows: 1,
};

/// A folder that goes away with the test.
struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        let d = std::env::temp_dir().join(format!("n3xu5-podcasts-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&d).unwrap();
        Self(d)
    }
    fn at(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn write(path: &Path) -> SqlitePool {
    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true);
    let one = SqlitePoolOptions::new().max_connections(1);
    one.connect_with(options).await.unwrap()
}

/// The columns as an article of 2025 lists them. `explicit` and the dates are numbers.
const THEIRS: &str = "CREATE TABLE podcasts (id INTEGER PRIMARY KEY, url TEXT NOT NULL UNIQUE, title TEXT NOT NULL,
  lastUpdate INTEGER, link TEXT NOT NULL, lastHttpStatus INTEGER, dead INTEGER, contentType TEXT NOT NULL, itunesId INTEGER,
  originalUrl TEXT NOT NULL, itunesAuthor TEXT NOT NULL, itunesOwnerName TEXT NOT NULL, explicit INTEGER, imageUrl TEXT NOT NULL,
  itunesType TEXT NOT NULL, generator TEXT NOT NULL, newestItemPubdate INTEGER, language TEXT NOT NULL, oldestItemPubdate INTEGER,
  episodeCount INTEGER, popularityScore INTEGER, priority INTEGER, createdOn INTEGER, updateFrequency INTEGER, chash TEXT NOT NULL,
  host TEXT NOT NULL, newestEnclosureUrl TEXT NOT NULL, podcastGuid TEXT NOT NULL, description TEXT NOT NULL,
  category1 TEXT NOT NULL, newestEnclosureDuration INTEGER)";

#[derive(Clone)]
struct Row {
    id: i64,
    url: String,
    title: String,
    author: String,
    about: String,
    dead: i64,
    explicit: i64,
    newest: i64,
    popularity: i64,
}

fn show(id: i64, title: &str) -> Row {
    Row {
        id,
        url: format!("https://feeds.example/{id}"),
        title: title.into(),
        author: String::new(),
        about: String::new(),
        dead: 0,
        explicit: 0,
        newest: NOW - 86_400 * id,
        popularity: 0,
    }
}

async fn theirs(path: &Path, rows: &[Row]) {
    let db = write(path).await;
    sqlx::raw_sql(THEIRS).execute(&db).await.unwrap();
    let mut tx = db.begin().await.unwrap();
    for r in rows {
        sqlx::query(
            "INSERT INTO podcasts (id, url, title, link, dead, contentType, originalUrl, itunesAuthor, itunesOwnerName, explicit,
               imageUrl, itunesType, generator, newestItemPubdate, language, popularityScore, chash, host, newestEnclosureUrl,
               podcastGuid, description, category1)
             VALUES (?, ?, ?, '', ?, '', '', ?, '', ?, 'https://img.example/' || ?, '', '', ?, 'EN-gb', ?, '', '', '', 'guid', ?, '')",
        )
        .bind(r.id)
        .bind(&r.url)
        .bind(&r.title)
        .bind(r.dead)
        .bind(&r.author)
        .bind(r.explicit)
        .bind(r.id)
        .bind(r.newest)
        .bind(r.popularity)
        .bind(&r.about)
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    tx.commit().await.unwrap();
    db.close().await;
}

async fn made(dir: &Dir, rows: &[Row]) -> Index {
    let from = dir.at("source.db");
    let _ = std::fs::remove_file(&from);
    theirs(&from, rows).await;
    build(&from, &dir.at("index.db"), MANY, NOW).await.unwrap();
    Index::new(dir.at("index.db"))
}

async fn titles(i: &Index, words: &str) -> Vec<String> {
    let found = i.search(words, false, 0, NOW).await.unwrap();
    found.into_iter().map(|s| s.title).collect()
}

#[tokio::test]
async fn live_shows_are_found_by_title_author_and_description() {
    let dir = Dir::new();
    let rows = [
        Row {
            author: "Ada Example".into(),
            about: "<p>Maps &amp; trams</p>".into(),
            ..show(1, "Night <b>Trams</b>")
        },
        Row {
            dead: 1,
            ..show(2, "Dead trams")
        },
        Row {
            url: "javascript:alert(1)".into(),
            ..show(3, "Bad trams")
        },
        Row {
            url: "ftp://a.example/".into(),
            ..show(4, "Old trams")
        },
        show(5, " \u{202e} "),
        show(6, "Café Olé"),
    ];
    let i = made(&dir, &rows).await;
    for words in ["trams", "TRAM", "night tra", "ada", "maps", "example trams"] {
        assert_eq!(titles(&i, words).await, ["Night Trams"], "{words}");
    }
    assert_eq!(titles(&i, "cafe ole").await, ["Café Olé"]);
    assert!(titles(&i, "nothing").await.is_empty());
    let s = i.by_id(1).await.unwrap().unwrap();
    assert_eq!(
        (s.about.as_str(), s.language.as_str(), s.guid.as_str()),
        ("Maps & trams", "en-gb", "guid")
    );
    assert_eq!(
        (s.image.as_deref(), s.newest),
        (Some("https://img.example/1"), NOW - 86_400)
    );
    assert_eq!(i.by_feed("https://feeds.example/1").await.unwrap(), Some(s));
    assert_eq!(
        i.by_feed("https://feeds.example/2").await.unwrap(),
        None,
        "a dead one"
    );
    assert_eq!(i.by_id(2).await.unwrap(), None);
}

#[tokio::test]
async fn the_best_ones_come_first() {
    let dir = Dir::new();
    let old = NOW - 400 * 86_400;
    let rows = [
        Row {
            about: "all about trams".into(),
            ..show(1, "A")
        },
        Row {
            author: "Trams Inc".into(),
            ..show(2, "B")
        },
        show(3, "The trams of the north"),
        Row {
            newest: old,
            ..show(4, "Radio one two")
        },
        show(5, "Radio one two"),
        Row {
            popularity: 20,
            newest: old,
            ..show(6, "Radio one two")
        },
        show(7, "News of the day"),
        show(8, "News"),
    ];
    let i = made(&dir, &rows).await;
    let ids = async |w: &str| {
        let found = i.search(w, false, 0, NOW).await.unwrap();
        found.iter().map(|s| s.id).collect::<Vec<_>>()
    };
    assert_eq!(ids("trams").await, [3, 2, 1], "title, author, description");
    assert_eq!(ids("radio").await, [6, 5, 4], "popular, alive, old");
    assert_eq!(ids("news").await, [8, 7], "the very title");
}

#[tokio::test]
async fn explicit_shows_can_be_hidden() {
    let dir = Dir::new();
    let i = made(
        &dir,
        &[
            Row {
                explicit: 1,
                ..show(1, "One x")
            },
            show(2, "Two x"),
        ],
    )
    .await;
    let count = async |hide| i.search("x", hide, 0, NOW).await.unwrap().len();
    assert_eq!((count(false).await, count(true).await), (2, 1));
    assert!(i.by_id(1).await.unwrap().unwrap().explicit);
}

#[tokio::test]
async fn no_word_is_a_command() {
    let dir = Dir::new();
    let i = made(&dir, &[show(1, "AT&T and \"C++\" or not near title: x*")]).await;
    // Every sign that FTS5 gives a meaning to, alone, doubled, and around words.
    for sign in [
        "\"", "'", "*", "^", "(", ")", "{", "}", ":", "+", "-", ",", ".", ";", "%", "\\", "/", "[",
        "]", "\0", "|", "&", "<", "=", "--", "/*",
    ] {
        for q in [
            sign.to_string(),
            sign.repeat(3),
            format!("{sign}and"),
            format!("and{sign}"),
            format!("a{sign}b {sign} c"),
        ] {
            i.search(&q, false, 0, NOW)
                .await
                .unwrap_or_else(|e| panic!("{q:?}: {e}"));
        }
    }
    for q in [
        "title:",
        "NOT x",
        "x OR y",
        "NEAR(a b)",
        "x AND",
        "\"x",
        "title : x",
        "- x",
        "{title}: x",
        "^x",
    ] {
        i.search(q, false, 0, NOW)
            .await
            .unwrap_or_else(|e| panic!("{q:?}: {e}"));
    }
    assert_eq!(titles(&i, "at&t").await.len(), 1);
    assert_eq!(titles(&i, "\"c++\"").await.len(), 1);
    // OR is a word like the others: both must be there.
    assert!(titles(&i, "title OR absent").await.is_empty());
    assert!(titles(&i, "  ").await.is_empty() && titles(&i, "!?").await.is_empty());
    assert!(titles(&i, &"word ".repeat(10_000)).await.is_empty());
    assert!(titles(&i, &"w".repeat(100_000)).await.is_empty());
    assert!(titles(&i, &"the-".repeat(1000)).await.is_empty());
    for (words, want) in [
        ("one two", Some("\"one\" \"two\"*")),
        ("a \"b", Some("\"a\" \"b\"")), // one letter is no start of a word
        ("C++ AT&T", Some("\"c\" \"at\" \"t\"")),
        ("the-the The THE", Some("\"the\"*")),
        (
            "a1 b2 c3 d4 e5 f6 g7 h8 i9 jjj",
            Some("\"a1\" \"b2\" \"c3\" \"d4\" \"e5\" \"f6\" \"g7\" \"h8\""),
        ),
        ("e\u{301}te\u{301}", Some("\"e\u{301}te\u{301}\"*")),
        ("東京", Some("\"東京\"*")),
        ("* - \"", None),
    ] {
        assert_eq!(question(words).as_deref(), want, "{words}");
    }
}

#[tokio::test]
async fn results_come_in_pages() {
    let dir = Dir::new();
    let rows: Vec<_> = (1..=70).map(|i| show(i, &format!("Trams {i}"))).collect();
    let i = made(&dir, &rows).await;
    let mut all = Vec::new();
    for page in 0..4 {
        let found = i.search("trams", false, page, NOW).await.unwrap();
        assert_eq!(found.len(), [30, 30, 10, 0][page as usize]);
        all.extend(found.into_iter().map(|s| s.id));
    }
    all.sort_unstable();
    all.dedup();
    assert_eq!(all.len(), 70, "each show one time");
    // A page that is not there is empty, not the last one again.
    let rows: Vec<_> = (1..=700).map(|i| show(i, &format!("Trams {i}"))).collect();
    let i = made(&dir, &rows).await;
    let count = async |page| i.search("trams", false, page, NOW).await.unwrap().len();
    assert_eq!(
        (count(19).await, count(20).await, count(u32::MAX).await),
        (30, 0, 0)
    );
}

#[tokio::test]
async fn the_popular_and_the_newest_shows_fill_the_size_and_a_date_to_come_is_no_help() {
    let dir = Dir::new();
    let mut rows: Vec<_> = (1..=9000)
        .map(|i| Row {
            about: "word ".repeat(40),
            ..show(i, &format!("Show {i}"))
        })
        .collect();
    rows[8999].newest = NOW + 10 * 365 * 86_400;
    rows[8998].newest = -5;
    rows[8997].popularity = 7;
    theirs(&dir.at("s.db"), &rows).await;
    let limits = Limits {
        max_bytes: 1 << 20,
        ..MANY
    };
    let b = build(&dir.at("s.db"), &dir.at("i.db"), limits, NOW)
        .await
        .unwrap();
    assert!(b.full && (2000..9000).contains(&b.shows), "{b:?}");
    let i = Index::new(dir.at("i.db"));
    for id in [1, 2000, 8998] {
        assert!(i.by_id(id).await.unwrap().is_some(), "{id}");
    }
    assert!(
        i.by_id(9000).await.unwrap().is_none(),
        "it says that it is from the future"
    );
    // Without the limit, all are there, and the file is not larger than what was measured for it.
    let b = build(&dir.at("s.db"), &dir.at("i.db"), MANY, NOW)
        .await
        .unwrap();
    assert_eq!((b.shows, b.full), (9000, false));
    assert_eq!(b.bytes, std::fs::metadata(dir.at("i.db")).unwrap().len());
    assert_eq!(i.by_id(9000).await.unwrap().unwrap().newest, 0);
}

#[tokio::test]
async fn a_bad_file_never_replaces_a_good_one() {
    let dir = Dir::new();
    let rows: Vec<_> = (1..=100).map(|i| show(i, "Trams")).collect();
    let i = made(&dir, &rows).await;
    let (out, good) = (
        dir.at("index.db"),
        std::fs::read(dir.at("index.db")).unwrap(),
    );
    let refused = async |name: &str| {
        let e = build(&dir.at(name), &out, MANY, NOW).await.unwrap_err();
        assert_eq!(std::fs::read(&out).unwrap(), good, "{name}");
        assert!(!dir.at("index.new").exists(), "{name}");
        e
    };

    // Less than half of the shows: something went wrong there.
    theirs(&dir.at("small.db"), &rows[..49]).await;
    assert!(matches!(
        refused("small.db").await,
        BuildError::Small { new: 49, old: 100 }
    ));
    theirs(&dir.at("none.db"), &[]).await;
    assert!(matches!(
        refused("none.db").await,
        BuildError::Small { new: 0, .. }
    ));

    refused("missing.db").await;
    std::fs::write(dir.at("text.db"), "<html>not found</html>").unwrap();
    refused("text.db").await;
    std::fs::write(dir.at("empty.db"), "").unwrap();
    refused("empty.db").await;
    let db = write(&dir.at("other.db")).await;
    sqlx::raw_sql("CREATE TABLE podcasts (a)")
        .execute(&db)
        .await
        .unwrap();
    db.close().await;
    refused("other.db").await;

    // A file that was cut, and one with wrong bytes in the middle.
    let source = std::fs::read(dir.at("source.db")).unwrap();
    std::fs::write(dir.at("cut.db"), &source[..source.len() / 2]).unwrap();
    refused("cut.db").await;
    let mut wrong = source.clone();
    let at = wrong.len() / 2;
    wrong[at..at + 3000].fill(0xa5);
    std::fs::write(dir.at("wrong.db"), wrong).unwrap();
    refused("wrong.db").await;
    // An index that no longer agrees with its table: only the check of the whole file sees it.
    let db = write(&dir.at("twisted.db")).await;
    sqlx::raw_sql(THEIRS).execute(&db).await.unwrap();
    sqlx::raw_sql(
        "INSERT INTO podcasts (id, url, title, link, dead, contentType, originalUrl, itunesAuthor, itunesOwnerName, imageUrl, itunesType,
           generator, language, chash, host, newestEnclosureUrl, podcastGuid, description, category1)
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 200)
         SELECT i, 'https://a.example/' || i, 'x', '', 0, '', '', '', '', '', '', '', '', '', '', '', '', '', '' FROM n;
         PRAGMA writable_schema = ON;
         UPDATE sqlite_schema SET sql = replace(sql, 'generator TEXT NOT NULL', 'generator TEXT NOT NULL CHECK (0)');
         UPDATE sqlite_schema SET rootpage = 2 WHERE type = 'index';",
    )
    .execute(&db)
    .await
    .unwrap();
    db.close().await;
    refused("twisted.db").await;

    let many = Limits {
        min_shows: 101,
        ..MANY
    };
    let e = build(&dir.at("source.db"), &dir.at("new.db"), many, NOW)
        .await
        .unwrap_err();
    assert!(matches!(e, BuildError::Small { new: 100, old: 0 }), "{e}");
    assert!(!dir.at("new.db").exists());

    // A value that SQLite computes for each row, here for hours, and a table that a module makes.
    for (name, sql) in [
        (
            "computed.db",
            format!(
                "{}, slow TEXT AS (hex(zeroblob(20000000)) || id) NOT NULL)",
                THEIRS.trim_end_matches(')')
            ),
        ),
        (
            "stored.db",
            format!(
                "{}, slow TEXT AS (title || id) STORED)",
                THEIRS.trim_end_matches(')')
            ),
        ),
        (
            "module.db",
            "CREATE VIRTUAL TABLE podcasts USING fts5(id, url, title, dead)".into(),
        ),
    ] {
        let db = write(&dir.at(name)).await;
        sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
            .execute(&db)
            .await
            .unwrap();
        db.close().await;
        let e = refused(name).await;
        assert!(e.to_string().contains("no ordinary table"), "{name}: {e}");
    }

    // `podcasts` that is a program: this one has no end.
    let db = write(&dir.at("view.db")).await;
    sqlx::raw_sql(
        "CREATE VIEW podcasts AS WITH RECURSIVE n(id) AS (SELECT 1 UNION ALL SELECT id + 1 FROM n)
           SELECT id, 'https://a.example/' || id AS url, 'x' AS title, 0 AS dead, 1 AS newestItemPubdate FROM n",
    )
    .execute(&db)
    .await
    .unwrap();
    db.close().await;
    assert!(refused("view.db").await.to_string().contains("no table"));

    let full = Limits {
        min_free: u64::MAX,
        ..MANY
    };
    let e = build(&dir.at("source.db"), &out, full, NOW)
        .await
        .unwrap_err();
    assert!(matches!(e, BuildError::Disk(_)));
    assert_eq!(
        titles(&i, "trams").await.len(),
        30,
        "search works all the time"
    );
}

#[tokio::test]
async fn strange_values_cost_only_themselves() {
    let dir = Dir::new();
    let from = dir.at("s.db");
    theirs(
        &from,
        &[
            show(1, "One x"),
            show(2, "Two x"),
            show(3, "Three x"),
            show(4, &format!("Four x {}", "é".repeat(5000))),
        ],
    )
    .await;
    let db = write(&from).await;
    sqlx::raw_sql(
        "UPDATE podcasts SET title = CAST(X'54776fff2078' AS TEXT), itunesAuthor = X'00ff', explicit = 'yes', popularityScore = 1e300,
           newestItemPubdate = 'soon', podcastGuid = zeroblob(5000000) WHERE id = 2;
         UPDATE podcasts SET url = 'HTTPS://FEEDS.example:443/1', dead = NULL WHERE id = 3;",
    )
    .execute(&db)
    .await
    .unwrap();
    db.close().await;
    build(&from, &dir.at("i.db"), MANY, NOW).await.unwrap();
    let i = Index::new(dir.at("i.db"));
    let two = i.by_id(2).await.unwrap().unwrap();
    assert_eq!(
        (two.title.as_str(), two.explicit, two.newest),
        ("Two\u{fffd} x", false, 0)
    );
    assert!(two.guid.len() <= 36);
    assert!(
        i.by_id(3).await.unwrap().is_none(),
        "nobody says that it lives"
    );
    assert!(i.by_id(4).await.unwrap().unwrap().title.len() <= 300);
    // One address in two forms is one show, and the newer one stays.
    let twin = Row {
        url: "HTTPS://FEEDS.example:443/1".into(),
        ..show(9, "Twin x")
    };
    let i = made(&dir, &[show(1, "One x"), twin]).await;
    assert_eq!(titles(&i, "x").await, ["One x"]);
}

#[tokio::test]
async fn a_new_file_is_taken_without_a_restart() {
    let dir = Dir::new();
    let i = Index::new(dir.at("index.db"));
    assert!(!i.is_there().await);
    assert!(titles(&i, "x").await.is_empty());
    assert_eq!(i.by_id(1).await.unwrap(), None);
    made(&dir, &[show(1, "One x")]).await;
    assert_eq!(titles(&i, "x").await, ["One x"]);
    made(
        &dir,
        &[show(1, "New x"), show(2, "More x"), show(3, "Another x")],
    )
    .await;
    assert_eq!(titles(&i, "x").await.len(), 3);
    std::fs::write(dir.at("index.db"), "not a database").unwrap();
    assert!(i.search("x", false, 0, NOW).await.is_err() || !i.is_there().await);
}

#[tokio::test]
async fn the_file_is_only_read() {
    let dir = Dir::new();
    made(&dir, &[show(1, "One x")]).await;
    let db = open_untrusted(&dir.at("index.db"), 1).await.unwrap();
    for sql in [
        "DELETE FROM shows",
        "CREATE TABLE x (a)",
        "INSERT INTO words(words) VALUES ('rebuild')",
    ] {
        assert!(sqlx::raw_sql(sql).execute(&db).await.is_err(), "{sql}");
    }
    for (name, want) in [
        ("trusted_schema", 0),
        ("cell_size_check", 1),
        ("mmap_size", 0),
        ("query_only", 1),
    ] {
        let got: Option<i64> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!("PRAGMA {name}")))
            .fetch_optional(&db)
            .await
            .unwrap();
        assert_eq!(got.unwrap_or(0), want, "{name}");
    }
}
