//! The weekly cycle's checks (n3xu5-rs `docs/CYCLE.md`, WebCraft `docs/cycle.md`): the stage ledger, the week records and a pull
//! request's description. Standard library only, so the same file runs in n3xu5-rs (canonical:
//! `bins/cycle/src/cycle.rs`) and in WebCraft's `cargo xtask ci` (`xtask/src/cycle.rs`, a copy).
//! Change both together; each says which rule (C1, W2, P1…) a message comes from.

use std::fmt;
use std::path::Path;

/// The four stages of the cycle, in order. `Exited` is the charter's exit: off the active list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    Nigredo,
    Albedo,
    Rubedo,
    Exited,
}

impl Stage {
    fn parse(s: &str) -> Option<Stage> {
        match s.trim().to_ascii_lowercase().as_str() {
            "nigredo" => Some(Stage::Nigredo),
            "albedo" => Some(Stage::Albedo),
            "rubedo" => Some(Stage::Rubedo),
            "exited" => Some(Stage::Exited),
            _ => None,
        }
    }
}

/// A calendar day. Only what the checks need: parse, order, weekday, today.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Day {
    y: i64,
    m: i64,
    d: i64,
}

impl Day {
    pub fn parse(s: &str) -> Option<Day> {
        let s = s.trim();
        let mut it = s.splitn(3, '-');
        let (y, m, d) = (it.next()?, it.next()?, it.next()?);
        if y.len() != 4 || m.len() != 2 || d.len() != 2 {
            return None;
        }
        let day = Day {
            y: y.parse().ok()?,
            m: m.parse().ok()?,
            d: d.parse().ok()?,
        };
        // Round-trips through the day count only when the date exists (no 2026-02-30).
        (Day::from_days(day.days()) == day && (1..=12).contains(&day.m)).then_some(day)
    }

    /// Days since 1970-01-01 (proleptic Gregorian; H. Hinnant's `days_from_civil`).
    fn days(self) -> i64 {
        let y = if self.m <= 2 { self.y - 1 } else { self.y };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let mp = (self.m + 9) % 12;
        let doy = (153 * mp + 2) / 5 + self.d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    fn from_days(z: i64) -> Day {
        let z = z + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        Day {
            y: yoe + era * 400 + i64::from(m <= 2),
            m,
            d,
        }
    }

    pub fn is_wednesday(self) -> bool {
        // 1970-01-01 was a Thursday, so Wednesday is 6 days on from it.
        self.days().rem_euclid(7) == 6
    }

    pub fn plus(self, n: i64) -> Day {
        Day::from_days(self.days() + n)
    }

    /// Today in UTC, from the system clock.
    pub fn today() -> Day {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        Day::from_days(i64::try_from(secs / 86_400).unwrap_or(0))
    }
}

impl fmt::Display for Day {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.y, self.m, self.d)
    }
}

/// What a check found. Errors fail the gate; warnings are printed and don't.
#[derive(Default, Debug)]
pub struct Report {
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

fn empty_cell(s: &str) -> bool {
    matches!(s.trim(), "" | "-" | "—" | "–")
}

fn cells(line: &str) -> Vec<String> {
    let inner = line.trim().trim_start_matches('|').trim_end_matches('|');
    inner.split('|').map(|c| c.trim().to_owned()).collect()
}

/// A pointer to evidence: an https address (accepted as written) or a path in the repository,
/// bare, in backticks or as a Markdown link, which must exist.
fn pointer_ok(root: &Path, cell: &str) -> Result<(), String> {
    let cell = cell.trim();
    let target = match (cell.find("]("), cell.rfind(')')) {
        (Some(a), Some(b)) if b > a + 2 => &cell[a + 2..b],
        _ => cell.trim_matches('`'),
    };
    if target.starts_with("https://") {
        return Ok(());
    }
    let path = target.split('#').next().unwrap_or(target).trim();
    if path.is_empty() || path.contains("..") || path.starts_with('/') {
        return Err(format!(
            "`{cell}` is not a repository path or an https address"
        ));
    }
    if root.join(path).exists() {
        Ok(())
    } else {
        Err(format!("`{path}` does not exist"))
    }
}

/// C1–C7 over `docs/cycle/LEDGER.md`.
pub fn check_ledger(root: &Path, text: &str, today: Day, r: &mut Report) {
    const COLS: [&str; 7] = [
        "artifact",
        "stage",
        "since",
        "witnessed",
        "critique",
        "friction",
        "eightfold",
    ];
    let mut header: Option<Vec<usize>> = None;
    let mut seen: Vec<String> = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let at = format!("LEDGER.md:{}", n + 1);
        if !line.trim_start().starts_with('|') {
            header = None;
            continue;
        }
        let row = cells(line);
        if row
            .iter()
            .all(|c| c.chars().all(|ch| matches!(ch, '-' | ':' | ' ')))
        {
            continue;
        }
        let Some(idx) = &header else {
            let lower: Vec<String> = row.iter().map(|c| c.to_ascii_lowercase()).collect();
            let found: Option<Vec<usize>> = COLS
                .iter()
                .map(|c| lower.iter().position(|h| h == c))
                .collect();
            match found {
                Some(i) => header = Some(i),
                None => r.errors.push(format!(
                    "{at}: C0 a ledger table needs the columns {}",
                    COLS.join(", ")
                )),
            }
            continue;
        };
        let get = |k: usize| {
            idx.get(k)
                .and_then(|&i| row.get(i))
                .map(String::as_str)
                .unwrap_or("")
        };
        let artifact = get(0).to_owned();
        if empty_cell(&artifact) {
            r.errors
                .push(format!("{at}: C1 every row names its artifact"));
            continue;
        }
        let at = format!("{at} ({artifact})");
        if seen.contains(&artifact) {
            r.errors.push(format!("{at}: C1 artifact listed twice"));
        }
        seen.push(artifact.clone());
        let Some(stage) = Stage::parse(get(1)) else {
            r.errors.push(format!(
                "{at}: C2 stage `{}` is not nigredo, albedo, rubedo or exited",
                get(1)
            ));
            continue;
        };
        match Day::parse(get(2)) {
            None => r
                .errors
                .push(format!("{at}: C3 `since` must be a date, YYYY-MM-DD")),
            Some(d) if d > today => r
                .errors
                .push(format!("{at}: C3 `since` {d} is in the future")),
            Some(_) => {}
        }
        if stage >= Stage::Albedo {
            match Day::parse(get(3)) {
                None => r.errors.push(format!(
                    "{at}: C4 albedo and later need the date a human watched it work (`witnessed`)"
                )),
                Some(w) if Day::parse(get(2)).is_some_and(|s| w > s) => r
                    .errors
                    .push(format!("{at}: C4 witnessed {w} after the stage began")),
                Some(_) => {}
            }
        }
        // A pointer that's written must resolve, whatever the stage; it's required from its stage on.
        for (col, rule, name, from, what) in [
            (
                4,
                "C5",
                "critique",
                Stage::Rubedo,
                "a pointer to the written critique",
            ),
            (
                5,
                "C6",
                "friction",
                Stage::Exited,
                "a pointer to the recorded outside friction",
            ),
        ] {
            if empty_cell(get(col)) {
                if stage >= from {
                    r.errors
                        .push(format!("{at}: {rule} {from:?} and later need {what}"));
                }
            } else if let Err(e) = pointer_ok(root, get(col)) {
                r.errors.push(format!("{at}: {rule} {name}: {e}"));
            }
        }
        let eight = get(6).trim();
        let score = if empty_cell(eight) {
            None
        } else {
            match eight
                .strip_suffix("/8")
                .and_then(|n| n.trim().parse::<u8>().ok())
                .filter(|n| *n <= 8)
            {
                Some(n) => Some(n),
                None => {
                    r.errors.push(format!(
                        "{at}: C7 eightfold is written n/8 (0 to 8), not `{eight}`"
                    ));
                    continue;
                }
            }
        };
        if stage == Stage::Exited && score != Some(8) {
            r.errors
                .push(format!("{at}: C7 exited needs all eight conditions (8/8)"));
        }
    }
}

const WEEK_HEADINGS: [&str; 5] = [
    "## Nigredo",
    "## Albedo",
    "## Rubedo",
    "## Deploy review",
    "## Exits",
];

/// The body of a `## ` section: its lines up to the next heading of that level or above,
/// without HTML comments (the template's guidance) or blank lines.
fn section_body<'a>(text: &'a str, heading: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut inside = false;
    let mut in_comment = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("## ") || t.starts_with("# ") {
            inside = t == heading;
            continue;
        }
        if !inside {
            continue;
        }
        let mut rest = t;
        let mut kept = String::new();
        loop {
            if in_comment {
                match rest.find("-->") {
                    Some(i) => {
                        in_comment = false;
                        rest = &rest[i + 3..];
                    }
                    None => break,
                }
            } else {
                match rest.find("<!--") {
                    Some(i) => {
                        kept.push_str(&rest[..i]);
                        in_comment = true;
                        rest = &rest[i + 4..];
                    }
                    None => {
                        kept.push_str(rest);
                        break;
                    }
                }
            }
        }
        if !kept.trim().is_empty() {
            out.push(line);
        }
    }
    out
}

/// W1–W4 over `docs/cycle/weeks/*.md`.
pub fn check_weeks(dir: &Path, today: Day, r: &mut Report) {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) => {
            r.errors.push(format!("W0 {}: {e}", dir.display()));
            return;
        }
    };
    let mut days = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(stem) = name.strip_suffix(".md") else {
            continue;
        };
        let Some(day) = Day::parse(stem).filter(|d| d.is_wednesday()) else {
            r.errors.push(format!("weeks/{name}: W1 a week record is named by its Wednesday deploy window, YYYY-MM-DD.md"));
            continue;
        };
        let text = std::fs::read_to_string(entry.path()).unwrap_or_default();
        let headings: Vec<&str> = text
            .lines()
            .map(str::trim)
            .filter(|l| l.starts_with("## "))
            .collect();
        let mut next = headings.iter();
        if let Some(h) = WEEK_HEADINGS.iter().find(|h| !next.any(|l| l == *h)) {
            r.errors.push(format!(
                "weeks/{name}: W2 needs the sections {}, in that order (missing or out of order: `{h}`)",
                WEEK_HEADINGS.join(", ")
            ));
        }
        if day < today && section_body(&text, "## Deploy review").is_empty() {
            r.warnings.push(format!(
                "weeks/{name}: W4 the window has passed and `## Deploy review` is still empty"
            ));
        }
        days.push(day);
    }
    // The week that contains today ends at the first Wednesday on or after it.
    let mut window = today;
    while !window.is_wednesday() {
        window = window.plus(1);
    }
    if !days.contains(&window) {
        r.warnings.push(format!("W3 no record for this week yet: add docs/cycle/weeks/{window}.md from docs/cycle/WEEK-TEMPLATE.md"));
    }
}

/// The whole repository: the ledger and the week records.
pub fn check_repo(root: &Path, today: Day) -> Report {
    let mut r = Report::default();
    let ledger = root.join("docs/cycle/LEDGER.md");
    match std::fs::read_to_string(&ledger) {
        Ok(t) => check_ledger(root, &t, today, &mut r),
        Err(e) => r.errors.push(format!("C0 {}: {e}", ledger.display())),
    }
    check_weeks(&root.join("docs/cycle/weeks"), today, &mut r);
    r
}

/// What a pull request's description says, with Markdown emphasis taken off a line's start.
fn field<'a>(body: &'a str, key: &str) -> Option<&'a str> {
    body.lines()
        .find_map(|l| {
            let t = l.trim().trim_start_matches(['*', '_', '-', ' ']);
            let lower = t.to_ascii_lowercase();
            lower
                .starts_with(key)
                .then(|| t[key.len()..].trim_start_matches(['*', '_']).trim())
        })
        // A template's guidance, left in place, isn't an answer.
        .map(|v| v.split("<!--").next().unwrap_or("").trim())
}

/// P1–P2 over a pull request's description.
pub fn check_pr_body(body: &str) -> Vec<String> {
    let mut errors = Vec::new();
    const KINDS: [&str; 5] = ["nigredo", "albedo", "rubedo", "exit", "upkeep"];
    match field(body, "cycle:") {
        Some(v) if KINDS.iter().any(|k| v.to_ascii_lowercase().starts_with(k)) => {}
        _ => errors.push(format!(
            "P1 the description needs a line `Cycle: <{}>` naming the stage this work is (the weekly cycle's doc, §4)",
            KINDS.join(" | ")
        )),
    }
    if field(body, "deploy review:").is_none_or(str::is_empty) {
        errors.push("P2 the description needs a line `Deploy review: …` saying what deploy day should weigh, or `nothing to weigh`".to_owned());
    }
    errors
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(s: &str) -> Day {
        Day::parse(s).unwrap_or(Day { y: 0, m: 0, d: 0 })
    }

    const HEAD: &str = "| Artifact | Stage | Since | Witnessed | Critique | Friction | Eightfold |\n|---|---|---|---|---|---|---|\n";

    fn ledger(rows: &str) -> Report {
        let mut r = Report::default();
        check_ledger(
            Path::new("."),
            &format!("{HEAD}{rows}"),
            day("2026-12-14"),
            &mut r,
        );
        r
    }

    #[test]
    fn days_round_trip_and_wednesdays_are_found() {
        assert!(day("2026-12-16").is_wednesday());
        assert!(!day("2026-12-14").is_wednesday());
        assert!(Day::parse("2026-02-30").is_none());
        assert!(day("2026-12-31").plus(1) > day("2026-12-31"));
        assert_eq!(day("2024-02-28").plus(1).to_string(), "2024-02-29");
    }

    #[test]
    fn each_stage_needs_the_evidence_of_the_one_before() {
        assert!(
            ledger("| a | nigredo | 2026-12-01 | — | — | — | — |\n")
                .errors
                .is_empty()
        );
        assert!(
            !ledger("| a | albedo | 2026-12-01 | — | — | — | — |\n")
                .errors
                .is_empty()
        );
        assert!(
            ledger("| a | albedo | 2026-12-02 | 2026-12-01 | — | — | — |\n")
                .errors
                .is_empty()
        );
        assert!(
            !ledger("| a | albedo | 2026-12-01 | 2026-12-02 | — | — | — |\n")
                .errors
                .is_empty()
        );
        assert!(
            !ledger("| a | rubedo | 2026-12-02 | 2026-12-01 | — | — | — |\n")
                .errors
                .is_empty()
        );
        assert!(
            !ledger("| a | rubedo | 2026-12-02 | 2026-12-01 | `no/such/file.md` | — | — |\n")
                .errors
                .is_empty()
        );
        assert!(
            ledger("| a | rubedo | 2026-12-02 | 2026-12-01 | https://example.org/c | — | — |\n")
                .errors
                .is_empty()
        );
        let exit = "| a | exited | 2026-12-02 | 2026-12-01 | https://example.org/c | https://example.org/f |";
        assert!(!ledger(&format!("{exit} 7/8 |\n")).errors.is_empty());
        assert!(ledger(&format!("{exit} 8/8 |\n")).errors.is_empty());
    }

    #[test]
    fn rows_are_unique_dated_and_staged() {
        assert!(!ledger("| a | nigredo | 2026-12-01 | — | — | — | — |\n| a | nigredo | 2026-12-01 | — | — | — | — |\n").errors.is_empty());
        assert!(
            !ledger("| a | citrinitas | 2026-12-01 | — | — | — | — |\n")
                .errors
                .is_empty()
        );
        assert!(
            !ledger("| a | nigredo | 2027-01-01 | — | — | — | — |\n")
                .errors
                .is_empty()
        );
        assert!(
            !ledger("| a | nigredo | 2026-12-01 | — | — | — | 9/8 |\n")
                .errors
                .is_empty()
        );
    }

    #[test]
    fn a_description_names_its_stage_and_what_deploy_day_weighs() {
        assert_eq!(
            check_pr_body("Before: x\n\n**Cycle:** nigredo\nDeploy review: touches sign-in").len(),
            0
        );
        assert_eq!(
            check_pr_body("Cycle: soon\nDeploy review: nothing to weigh").len(),
            1
        );
        assert_eq!(check_pr_body("Deploy review:").len(), 2);
        assert_eq!(
            check_pr_body("Cycle: <!-- nigredo | albedo -->\nDeploy review: <!-- what -->").len(),
            2
        );
    }

    #[test]
    fn template_guidance_is_not_content() {
        let text = "## Deploy review\n<!-- what went out\nand why -->\n\n## Exits\n- x\n";
        assert!(section_body(text, "## Deploy review").is_empty());
        assert_eq!(section_body(text, "## Exits").len(), 1);
    }
}
