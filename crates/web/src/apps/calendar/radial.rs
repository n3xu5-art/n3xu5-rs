//! `/cal/?view=radial`: the calendar as nested rings (Nova, 2026-12-14: "fractal style. Each
//! radian in a larger view is a new circle in a smaller one").
//!
//! Four levels, each a ring whose segments are the next level down:
//!
//! | level | ring of | each segment's little circle shows |
//! |---|---|---|
//! | year  | 12 months | that month's weeks |
//! | month | its weeks (clipped to the month) | that week's days |
//! | week  | 7 days | that day's 24 hours |
//! | day   | 24 hours (a clock face, midnight at the top) | that hour's quarters |
//!
//! A segment is a link that zooms into it, so the whole thing works with no JavaScript and
//! with the keyboard; every link carries an `aria-label` that says what it is and how many
//! events it holds. Arcs are proportional to time, so a short month is a thinner slice.
//!
//! Times: the server lays the rings out at a fixed offset, `off` (minutes east of UTC, from
//! the URL, UTC when absent), as the rest of the calendar renders UTC. A few lines of inline
//! script then work out the member's own offset (their time-zone setting, else the browser's)
//! for the period on screen and reload with it, so the rings match their wall clock. Printed
//! times stay `<time data-unix>` for `datefmt.mjs`.

use axum::http::StatusCode;
use axum::response::Response;
use jiff::tz::{Offset, TimeZone};
use sqlx::SqlitePool;

use super::{Ev, FEED_HINT, MONTHS, esc, expand, fmt_when, jsdate, query_param, visible};
use crate::access::Caller;
use crate::error::AppError;
use crate::session::Session;

const DAY: i64 = 86_400;
/// The furthest any real zone is from UTC (UTC+14), in minutes.
const OFF_MAX: i64 = 14 * 60;
const DAY_NAMES: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const DAY_NAMES_LONG: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
pub(super) const MONTH_NAMES_LONG: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

// geometry (viewBox -200 -200 400 400)
const R_OUT: f64 = 170.0;
const R_IN: f64 = 110.0;
const R_MID: f64 = (R_OUT + R_IN) / 2.0;
const R_LABEL: f64 = 186.0;
const MINI_MAX: f64 = (R_OUT - R_IN) / 2.0 - 4.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Level {
    Year,
    Month,
    Week,
    Day,
}

impl Level {
    fn from_param(s: Option<&str>) -> Level {
        match s {
            Some("month") => Level::Month,
            Some("week") => Level::Week,
            Some("day") => Level::Day,
            _ => Level::Year,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Level::Year => "year",
            Level::Month => "month",
            Level::Week => "week",
            Level::Day => "day",
        }
    }
}

/// A point in time as the member's wall clock reads it: UTC arithmetic on shifted seconds.
type Local = i64;

/// Where the view is: a level and the local instant its period starts at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Place {
    pub level: Level,
    pub start: Local,
}

/// One slice of a ring: `[start, end)` in local seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Span {
    pub start: Local,
    pub end: Local,
}

fn ymd(t: Local) -> (i64, i64, i64) {
    let p = jsdate::parts(t);
    (p.year, p.month0, p.day)
}

fn midnight(t: Local) -> Local {
    t - t.rem_euclid(DAY)
}

fn week_start_of(t: Local, week_start: i64) -> Local {
    let d = midnight(t);
    let offset = (jsdate::parts(d).weekday - week_start).rem_euclid(7);
    d - offset * DAY
}

/// The period a level shows around local instant `t`.
pub(super) fn place(level: Level, t: Local, week_start: i64) -> Place {
    let (y, m0, _) = ymd(t);
    let start = match level {
        Level::Year => jsdate::utc(y, 0, 1, 0, 0, 0),
        Level::Month => jsdate::utc(y, m0, 1, 0, 0, 0),
        Level::Week => week_start_of(t, week_start),
        Level::Day => midnight(t),
    };
    Place { level, start }
}

pub(super) fn period_end(p: Place) -> Local {
    let (y, m0, _) = ymd(p.start);
    match p.level {
        Level::Year => jsdate::utc(y + 1, 0, 1, 0, 0, 0),
        Level::Month => jsdate::utc(y, m0 + 1, 1, 0, 0, 0),
        Level::Week => p.start + 7 * DAY,
        Level::Day => p.start + DAY,
    }
}

fn child(level: Level) -> Option<Level> {
    match level {
        Level::Year => Some(Level::Month),
        Level::Month => Some(Level::Week),
        Level::Week => Some(Level::Day),
        Level::Day => None,
    }
}

/// The segments of `p`'s ring. Weeks in a month are clipped to the month.
pub(super) fn segments(p: Place, week_start: i64) -> Vec<Span> {
    let end = period_end(p);
    let mut out = Vec::new();
    match p.level {
        Level::Year => {
            let (y, _, _) = ymd(p.start);
            for m0 in 0..12 {
                out.push(Span {
                    start: jsdate::utc(y, m0, 1, 0, 0, 0),
                    end: jsdate::utc(y, m0 + 1, 1, 0, 0, 0),
                });
            }
        }
        Level::Month => {
            let mut ws = week_start_of(p.start, week_start);
            while ws < end {
                out.push(Span {
                    start: ws.max(p.start),
                    end: (ws + 7 * DAY).min(end),
                });
                ws += 7 * DAY;
            }
        }
        Level::Week => {
            for i in 0..7 {
                out.push(Span {
                    start: p.start + i * DAY,
                    end: p.start + (i + 1) * DAY,
                });
            }
        }
        Level::Day => {
            for h in 0..24 {
                out.push(Span {
                    start: p.start + h * 3600,
                    end: p.start + (h + 1) * 3600,
                });
            }
        }
    }
    out
}

/// What a segment's little circle is split into: the next level's segments, or quarter hours.
fn sub_spans(level: Level, seg: Span, week_start: i64) -> Vec<Span> {
    match child(level) {
        Some(Level::Week) => {
            // A month's week (already clipped): its days.
            (0..((seg.end - seg.start) / DAY))
                .map(|i| Span {
                    start: seg.start + i * DAY,
                    end: seg.start + (i + 1) * DAY,
                })
                .collect()
        }
        Some(c) => segments(
            Place {
                level: c,
                start: seg.start,
            },
            week_start,
        ),
        None => (0..4)
            .map(|q| Span {
                start: seg.start + q * 900,
                end: seg.start + (q + 1) * 900,
            })
            .collect(),
    }
}

/// An event instance in local seconds. A zero-length event occupies its start instant.
#[derive(Clone)]
pub(super) struct Hit {
    pub start: Local,
    pub end: Local,
    pub ev: Ev,
}

impl Hit {
    fn touches(&self, s: Span) -> bool {
        if self.end > self.start {
            self.start < s.end && self.end > s.start
        } else {
            self.start >= s.start && self.start < s.end
        }
    }
}

fn count(hits: &[Hit], s: Span) -> usize {
    hits.iter().filter(|h| h.touches(s)).count()
}

// ── SVG ───────────────────────────────────────────────────────────────────────────────────

fn f(x: f64) -> String {
    let s = format!("{x:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

/// Clockwise from the top.
fn point(cx: f64, cy: f64, r: f64, turn: f64) -> (f64, f64) {
    let a = turn * std::f64::consts::TAU;
    (cx + r * a.sin(), cy - r * a.cos())
}

/// An annular sector from turn `a` to turn `b` (fractions of a full circle), or a whole ring.
pub(super) fn sector(cx: f64, cy: f64, r_in: f64, r_out: f64, a: f64, b: f64) -> String {
    if b - a >= 0.9999 {
        // Two half arcs per circle; the inner one wound the other way leaves a hole.
        let ring = |r: f64, sweep: u8| {
            format!(
                "M{} {}A{r} {r} 0 1 {sweep} {} {}A{r} {r} 0 1 {sweep} {} {}Z",
                f(cx),
                f(cy - r),
                f(cx),
                f(cy + r),
                f(cx),
                f(cy - r),
                r = f(r)
            )
        };
        let mut d = ring(r_out, 1);
        if r_in > 0.0 {
            d.push_str(&ring(r_in, 0));
        }
        return d;
    }
    let large = u8::from(b - a > 0.5);
    let (x0, y0) = point(cx, cy, r_out, a);
    let (x1, y1) = point(cx, cy, r_out, b);
    if r_in <= 0.0 {
        return format!(
            "M{} {}L{} {}A{r} {r} 0 {large} 1 {} {}Z",
            f(cx),
            f(cy),
            f(x0),
            f(y0),
            f(x1),
            f(y1),
            r = f(r_out)
        );
    }
    let (x2, y2) = point(cx, cy, r_in, b);
    let (x3, y3) = point(cx, cy, r_in, a);
    format!(
        "M{} {}A{ro} {ro} 0 {large} 1 {} {}L{} {}A{ri} {ri} 0 {large} 0 {} {}Z",
        f(x0),
        f(y0),
        f(x1),
        f(y1),
        f(x2),
        f(y2),
        f(x3),
        f(y3),
        ro = f(r_out),
        ri = f(r_in)
    )
}

/// How strongly a segment is tinted: 0 for none, then 0.3 .. 0.85 by share of the busiest.
fn tint(n: usize, max: usize) -> f64 {
    if n == 0 || max == 0 {
        0.0
    } else {
        0.3 + 0.55 * (n as f64 / max as f64)
    }
}

fn plural(n: usize, one: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {one}s")
    }
}

/// The view's URL. `&amp;` because it goes straight into attributes.
fn href(level: Level, t: Local, off: i64) -> String {
    let (y, m0, d) = ymd(t);
    format!(
        "/cal/?view=radial&amp;z={}&amp;y={y}&amp;m={}&amp;d={d}&amp;off={off}",
        level.name(),
        m0 + 1
    )
}

fn hour_label(h: i64, clock_24h: bool) -> String {
    if clock_24h {
        format!("{h:02}")
    } else {
        let suffix = if h < 12 { "a" } else { "p" };
        let hh = match h % 12 {
            0 => 12,
            x => x,
        };
        format!("{hh}{suffix}")
    }
}

fn hour_name(h: i64, clock_24h: bool) -> String {
    if clock_24h {
        format!("{h:02}:00")
    } else {
        let suffix = if h < 12 { "am" } else { "pm" };
        let hh = match h % 12 {
            0 => 12,
            x => x,
        };
        format!("{hh} {suffix}")
    }
}

fn day_long(t: Local) -> String {
    let p = jsdate::parts(t);
    format!(
        "{} {} {}, {}",
        DAY_NAMES_LONG[p.weekday.rem_euclid(7) as usize],
        MONTH_NAMES_LONG[p.month0.rem_euclid(12) as usize],
        p.day,
        p.year
    )
}

/// Short and long names of a ring segment.
fn seg_names(level: Level, s: Span, clock_24h: bool) -> (String, String) {
    let p = jsdate::parts(s.start);
    match level {
        Level::Year => (
            MONTHS[(p.month0 + 1) as usize].to_string(),
            format!("{} {}", MONTH_NAMES_LONG[p.month0 as usize], p.year),
        ),
        Level::Month => {
            let last = jsdate::parts(s.end - 1).day;
            let short = if last == p.day {
                p.day.to_string()
            } else {
                format!("{}–{}", p.day, last)
            };
            let month = MONTH_NAMES_LONG[p.month0 as usize];
            let long = if last == p.day {
                format!("week of {month} {}", p.day)
            } else {
                format!("week of {month} {} to {last}", p.day)
            };
            (short, long)
        }
        Level::Week => (
            format!("{} {}", DAY_NAMES[p.weekday.rem_euclid(7) as usize], p.day),
            day_long(s.start),
        ),
        Level::Day => (
            hour_label(p.hour, clock_24h),
            format!(
                "{} to {}",
                hour_name(p.hour, clock_24h),
                hour_name((p.hour + 1) % 24, clock_24h)
            ),
        ),
    }
}

fn period_title(p: Place) -> String {
    let s = jsdate::parts(p.start);
    match p.level {
        Level::Year => s.year.to_string(),
        Level::Month => format!("{} {}", MONTH_NAMES_LONG[s.month0 as usize], s.year),
        Level::Week => {
            let e = jsdate::parts(period_end(p) - 1);
            format!(
                "week of {} {} – {} {}, {}",
                MONTHS[(s.month0 + 1) as usize],
                s.day,
                MONTHS[(e.month0 + 1) as usize],
                e.day,
                e.year
            )
        }
        Level::Day => day_long(p.start),
    }
}

/// Event arcs on the day's clock face, inside the hour ring, one lane per overlap (three at
/// most; the rest share the innermost).
fn day_arcs(p: Place, hits: &[Hit], off: i64, clock_24h: bool) -> String {
    let end = period_end(p);
    let len = (end - p.start) as f64;
    let mut lanes: Vec<Local> = Vec::new();
    let mut out = String::new();
    let mut sorted: Vec<&Hit> = hits.iter().collect();
    sorted.sort_by_key(|h| (h.start, h.end));
    for h in sorted {
        let s = h.start.max(p.start);
        let e = if h.end > h.start {
            h.end.min(end)
        } else {
            (h.start + 600).min(end)
        };
        if e <= s {
            continue;
        }
        let lane = match lanes.iter().position(|&busy_until| busy_until <= s) {
            Some(i) => {
                lanes[i] = e;
                i
            }
            None if lanes.len() < 3 => {
                lanes.push(e);
                lanes.len() - 1
            }
            None => 2,
        };
        let r_out = 104.0 - lane as f64 * 14.0;
        let a = (s - p.start) as f64 / len;
        let b = ((e - p.start) as f64 / len).max(a + 0.004);
        let when = |t: Local| {
            let q = jsdate::parts(t);
            if clock_24h {
                format!("{:02}:{:02}", q.hour, q.minute)
            } else {
                let suffix = if q.hour < 12 { "am" } else { "pm" };
                let hh = match q.hour % 12 {
                    0 => 12,
                    x => x,
                };
                format!("{hh}:{:02} {suffix}", q.minute)
            }
        };
        let span_text = if h.end > h.start {
            format!("{} to {}", when(h.start), when(h.end))
        } else {
            when(h.start)
        };
        let label = format!("{}, {span_text}", h.ev.title);
        out.push_str(&format!(
            "<a class=\"rv-ev{}\" href=\"{}\" aria-label=\"{}\"><title>{}</title><path d=\"{}\"/></a>",
            if h.ev.visibility == "public" { " pub" } else { "" },
            event_href(h, off),
            esc(&label),
            esc(&label),
            sector(0.0, 0.0, r_out - 11.0, r_out, a, b),
        ));
    }
    out
}

fn event_href(h: &Hit, off: i64) -> String {
    // The list view's own month, in UTC as it renders.
    let p = jsdate::parts(h.start - off * 60);
    let recurring = h.ev.recurrence.as_deref().is_some_and(|r| !r.is_empty());
    format!(
        "/cal/?view=list&amp;y={}&amp;m={}{}",
        p.year,
        p.month0 + 1,
        if recurring {
            String::new()
        } else {
            format!("#e{}", h.ev.id)
        }
    )
}

/// The ring for `p`: its segments (zoom links, each with a little circle of its own parts)
/// and, on a day, the event arcs and the hand for now.
pub(super) fn ring(
    p: Place,
    hits: &[Hit],
    week_start: i64,
    off: i64,
    clock_24h: bool,
    now: Local,
) -> String {
    let end = period_end(p);
    let len = (end - p.start) as f64;
    let segs = segments(p, week_start);
    let counts: Vec<usize> = segs.iter().map(|&s| count(hits, s)).collect();
    let max = counts.iter().copied().max().unwrap_or(0);
    let mut body = String::new();
    let mut labels = String::new();
    for (i, &s) in segs.iter().enumerate() {
        let a = (s.start - p.start) as f64 / len;
        let b = (s.end - p.start) as f64 / len;
        let n = counts[i];
        let (short, long) = seg_names(p.level, s, clock_24h);
        let current = now >= s.start && now < s.end;
        let aria = format!(
            "{long}: {}{}",
            if n == 0 {
                "no events".to_string()
            } else {
                plural(n, "event")
            },
            if current { ", now" } else { "" }
        );
        // The little circle: this segment's own parts, tinted where they hold events.
        let (mx, my) = point(0.0, 0.0, R_MID, (a + b) / 2.0);
        let half = (b - a) * std::f64::consts::PI;
        let mr = (R_MID * half.sin() - 3.0).clamp(4.0, MINI_MAX);
        let subs = sub_spans(p.level, s, week_start);
        let sub_len = (s.end - s.start) as f64;
        let sub_counts: Vec<usize> = subs.iter().map(|&q| count(hits, q)).collect();
        let sub_max = sub_counts.iter().copied().max().unwrap_or(0);
        let mut mini = format!(
            "<circle class=\"rv-mini\" cx=\"{}\" cy=\"{}\" r=\"{}\"/>",
            f(mx),
            f(my),
            f(mr)
        );
        for (q, &sub) in subs.iter().enumerate() {
            let qa = (sub.start - s.start) as f64 / sub_len;
            let qb = (sub.end - s.start) as f64 / sub_len;
            let k = sub_counts[q];
            mini.push_str(&format!(
                "<path class=\"rv-sub{}\"{} d=\"{}\"/>",
                if k > 0 { " on" } else { "" },
                if k > 0 {
                    format!(" fill-opacity=\"{}\"", f(tint(k, sub_max)))
                } else {
                    String::new()
                },
                sector(mx, my, 0.0, mr, qa, qb)
            ));
        }
        let seg_path = format!(
            "<path class=\"rv-seg{}{}\"{} d=\"{}\"/>",
            if n > 0 { " on" } else { "" },
            if current { " now" } else { "" },
            if n > 0 {
                format!(" fill-opacity=\"{}\"", f(tint(n, max)))
            } else {
                String::new()
            },
            sector(0.0, 0.0, R_IN, R_OUT, a, b)
        );
        let inner = format!(
            "<title>{}</title>{seg_path}<g aria-hidden=\"true\">{mini}</g>",
            esc(&aria)
        );
        match child(p.level) {
            Some(c) => body.push_str(&format!(
                "<a class=\"rv-zoom\" href=\"{}\" aria-label=\"{}\">{inner}</a>",
                href(c, s.start, off),
                esc(&aria)
            )),
            // The clock face's hours are its dial; the event arcs carry what's on.
            None => body.push_str(&format!("<g class=\"rv-hour\">{inner}</g>")),
        }
        // Labels outside the ring; on the clock face every third hour.
        if p.level != Level::Day || i % 3 == 0 {
            let at = if p.level == Level::Day {
                a
            } else {
                (a + b) / 2.0
            };
            let (lx, ly) = point(0.0, 0.0, R_LABEL, at);
            labels.push_str(&format!(
                "<text x=\"{}\" y=\"{}\">{}</text>",
                f(lx),
                f(ly),
                esc(&short)
            ));
        }
    }
    let mut extra = String::new();
    if p.level == Level::Day {
        extra.push_str(&format!(
            "<g class=\"rv-arcs\" role=\"list\" aria-label=\"events on this day\">{}</g>",
            day_arcs(p, hits, off, clock_24h)
        ));
        if now >= p.start && now < end {
            let (hx, hy) = point(0.0, 0.0, R_OUT + 6.0, (now - p.start) as f64 / len);
            extra.push_str(&format!(
                "<line class=\"rv-hand\" aria-hidden=\"true\" x1=\"0\" y1=\"0\" x2=\"{}\" y2=\"{}\"/>",
                f(hx),
                f(hy)
            ));
        }
    }
    let total = hits.len();
    let title = period_title(p);
    let center = format!(
        "<g class=\"rv-center\" aria-hidden=\"true\"><text class=\"rv-big\" x=\"0\" y=\"-6\">{}</text><text x=\"0\" y=\"16\">{}</text></g>",
        esc(&match p.level {
            Level::Year => title.clone(),
            Level::Month => MONTH_NAMES_LONG[jsdate::parts(p.start).month0 as usize].to_string(),
            Level::Week => {
                let s = jsdate::parts(p.start);
                format!("{} {}", MONTHS[(s.month0 + 1) as usize], s.day)
            }
            Level::Day => {
                let s = jsdate::parts(p.start);
                format!("{} {}", MONTHS[(s.month0 + 1) as usize], s.day)
            }
        }),
        if total == 0 {
            "no events".to_string()
        } else {
            plural(total, "event")
        }
    );
    let level = match p.level {
        Level::Year => "month",
        Level::Month => "week",
        Level::Week => "day",
        Level::Day => "hour",
    };
    let ring_attrs = if p.level == Level::Day {
        " aria-hidden=\"true\"".to_string()
    } else {
        format!(" role=\"group\" aria-label=\"{level}s of {}\"", esc(&title))
    };
    format!(
        "<svg class=\"rv\" viewBox=\"-200 -200 400 400\" role=\"group\" aria-labelledby=\"rv-title\">\
<g class=\"rv-ring\"{ring_attrs}>{body}</g>\
<g class=\"rv-labels\" aria-hidden=\"true\">{labels}</g>{extra}{center}</svg>"
    )
}

// ── the page ──────────────────────────────────────────────────────────────────────────────

const STYLE: &str = "<style>.wrap{max-width:980px}\
.rv{display:block;width:min(100%,40rem);height:auto;margin:1rem auto;font-family:inherit;overflow:visible}\
.rv-seg{fill:var(--bg2);stroke:var(--border);stroke-width:1}\
.rv-seg.on{fill:var(--accent)}\
.rv-seg.now{stroke:var(--ok);stroke-width:2.5}\
.rv-mini{fill:var(--bg);stroke:var(--dim);stroke-width:.6}\
.rv-sub{fill:none;stroke:var(--dim);stroke-width:.35}\
.rv-sub.on{fill:var(--fg)}\
.rv-zoom:hover .rv-seg,.rv-zoom:focus-visible .rv-seg{stroke:var(--fg);stroke-width:2.5}\
.rv-zoom:focus{outline:none}.rv-zoom:focus-visible .rv-mini{stroke:var(--fg);stroke-width:1.5}\
.rv-labels text{fill:var(--dim);font-size:11px;text-anchor:middle;dominant-baseline:middle}\
.rv-center text{fill:var(--dim);font-size:12px;text-anchor:middle}\
.rv-center .rv-big{fill:var(--fg);font-size:22px;font-weight:900}\
.rv-ev path{fill:var(--accent2);stroke:var(--bg);stroke-width:1}\
.rv-ev.pub path{fill:var(--ok)}\
.rv-ev:hover path,.rv-ev:focus-visible path{stroke:var(--fg);stroke-width:2.5}.rv-ev:focus{outline:none}\
.rv-hand{stroke:var(--ok);stroke-width:2;stroke-linecap:round}\
.rv-crumbs{font-size:.82rem;color:var(--dim);text-align:center}.rv-crumbs a{color:var(--accent)}\
.rv-events{font-size:.85rem;margin:.6rem 0 0;margin-inline-start:1.2rem}.rv-events li{margin:.25rem 0}.rv-events .hint{display:inline}\
@media (prefers-reduced-motion:no-preference){.rv-seg,.rv-ev path{transition:stroke-width .12s}}\
</style>";

/// Sets `off` to the member's own offset for the period on screen (their time-zone setting,
/// else the browser's), once per address.
const TZ_SCRIPT: &str = "<script type=\"module\">
const el = document.querySelector('[data-rv-at]');
if (el) {
  let tz;
  try { tz = JSON.parse(document.querySelector('meta[name=\"n3xu5-dates\"]')?.content || '{}').time_zone || undefined; } catch {}
  const at = Number(el.dataset.rvAt);
  try {
    const o = Object.fromEntries(new Intl.DateTimeFormat('en-US', { timeZone: tz, hourCycle: 'h23', year: 'numeric', month: 'numeric', day: 'numeric', hour: 'numeric', minute: 'numeric', second: 'numeric' })
      .formatToParts(new Date(at * 1000)).map((x) => [x.type, x.value]));
    const want = Math.round((Date.UTC(+o.year, o.month - 1, +o.day, +o.hour, +o.minute, +o.second) / 1000 - at) / 60);
    const url = new URL(location.href);
    const key = 'rv-off:' + url.search;
    if (Number.isFinite(want) && String(want) !== (url.searchParams.get('off') ?? '0') && !sessionStorage.getItem(key)) {
      sessionStorage.setItem(key, '1');
      url.searchParams.set('off', String(want));
      location.replace(url.href);
    }
  } catch {}
}
</script>";

pub(super) async fn page(
    db: &SqlitePool,
    uri: &axum::http::Uri,
    sess: &Session,
) -> Result<Response, AppError> {
    let off = query_param(uri, "off")
        .and_then(|v| jsdate::parse_int(&v))
        .unwrap_or(0)
        .clamp(-OFF_MAX, OFF_MAX);
    let off_s = off * 60;
    let now_utc = super::now();
    let now = now_utc + off_s;
    let today = jsdate::parts(now);
    let int = |k: &str| query_param(uri, k).and_then(|v| jsdate::parse_int(&v));
    let level = Level::from_param(query_param(uri, "z").as_deref());
    // Any day that the period holds; out-of-range values fall back to today.
    let y = int("y")
        .filter(|y| (1..=9999).contains(y))
        .unwrap_or(today.year);
    let m = int("m")
        .filter(|m| (1..=12).contains(m))
        .unwrap_or(if int("y").is_some() {
            1
        } else {
            today.month0 + 1
        });
    let d = int("d").filter(|d| (1..=31).contains(d)).unwrap_or(
        if int("y").is_some() || int("m").is_some() {
            1
        } else {
            today.day
        },
    );
    // `utc` lets the 31st of a short month overflow; clamp to the month instead.
    let last = jsdate::parts(jsdate::utc(y, m, 1, 0, 0, 0) - DAY).day;
    let at = jsdate::utc(y, m - 1, d.min(last), 12, 0, 0);
    let p = place(level, at, sess.week_start);
    let end = period_end(p);

    let (from, to) = (p.start - off_s, end - off_s);
    let rows = visible(db, Caller::of(Some(sess)), "AND starts_at < ?", &[to]).await?;
    // Without the setting there is only the distance from UTC that the script gave.
    let zone = TimeZone::get(&sess.time_zone).unwrap_or_else(|_| {
        Offset::from_seconds(i32::try_from(off_s).unwrap_or_default())
            .map_or(TimeZone::UTC, TimeZone::fixed)
    });
    let mut hits = Vec::new();
    for ev in &rows {
        for inst in expand(ev, from, to, &zone) {
            let s = inst.starts_at;
            let e = inst.ends_at.filter(|&e| e != 0).unwrap_or(s);
            let h = Hit {
                start: s + off_s,
                end: e + off_s,
                ev: inst,
            };
            if h.touches(Span {
                start: p.start,
                end,
            }) {
                hits.push(h);
            }
        }
    }
    hits.sort_by_key(|h| h.start);

    let svg = ring(p, &hits, sess.week_start, off, sess.clock_24h, now);

    // Up one level, and along this one.
    let up = match p.level {
        Level::Year => None,
        Level::Month => Some(Level::Year),
        Level::Week => Some(Level::Month),
        Level::Day => Some(Level::Week),
    };
    let prev_t = match p.level {
        Level::Year => jsdate::add_years(p.start, -1),
        Level::Month => jsdate::add_months(p.start, -1),
        Level::Week => p.start - 7 * DAY,
        Level::Day => p.start - DAY,
    };
    let mut crumbs = vec![];
    let mut lvl = Some(Level::Year);
    while let Some(l) = lvl {
        let here = place(l, p.start, sess.week_start);
        let name = match l {
            Level::Year => jsdate::parts(here.start).year.to_string(),
            Level::Month => {
                let q = jsdate::parts(here.start);
                MONTH_NAMES_LONG[q.month0 as usize].to_string()
            }
            Level::Week => {
                let q = jsdate::parts(here.start);
                format!("week of {} {}", MONTHS[(q.month0 + 1) as usize], q.day)
            }
            Level::Day => {
                let q = jsdate::parts(here.start);
                format!("{} {}", DAY_NAMES[q.weekday.rem_euclid(7) as usize], q.day)
            }
        };
        if l == p.level {
            crumbs.push(format!(
                "<strong aria-current=\"page\">{}</strong>",
                esc(&name)
            ));
            break;
        }
        crumbs.push(format!(
            "<a href=\"{}\">{}</a>",
            href(l, here.start, off),
            esc(&name)
        ));
        lvl = child(l);
    }
    let up_link = up
        .map(|u| format!(" · <a href=\"{}\">zoom out</a>", href(u, p.start, off)))
        .unwrap_or_default();

    // The same period as text, for reading rather than looking.
    let shown: Vec<&Hit> = hits.iter().take(60).collect();
    let mut list = String::new();
    for h in &shown {
        list.push_str(&format!(
            "<li><a href=\"{}\">{}</a> <span class=\"hint\">{}</span></li>",
            event_href(h, off),
            esc(&h.ev.title),
            fmt_when(h.start - off_s, sess.clock_24h, &zone)
        ));
    }
    if hits.len() > shown.len() {
        list.push_str(&format!(
            "<li class=\"hint\">and {} more · <a href=\"/cal/?view=list\">list view</a></li>",
            hits.len() - shown.len()
        ));
    }
    let events = if hits.is_empty() {
        "<p class=\"hint\">nothing on the calendar in this stretch.</p>".to_string()
    } else {
        format!("<ul class=\"rv-events\">{list}</ul>")
    };
    let sign = if off < 0 { '−' } else { '+' };
    let zone = format!("UTC{sign}{:02}:{:02}", off.abs() / 60, off.abs() % 60);
    let title = period_title(p);
    let mid = p.start + (end - p.start) / 2 - off_s;
    let body = format!(
        "{STYLE}<h1>calendar — {handle}</h1>
{sealed}<a class=\"cta add-event\" href=\"/cal/?view=list#new-event\">+ new event</a>
<div class=\"view-toggle\"><a href=\"/cal/?view=month\">month</a> <a href=\"/cal/?view=list\">list</a> <a class=\"active\" href=\"{today_href}\">radial</a></div>
{feed_hint}
<div class=\"cal-nav\" data-rv-at=\"{mid}\">
  <a href=\"{prev}\" aria-label=\"previous {lname}\">← earlier</a>
  <span class=\"month-label\" id=\"rv-title\">{title_html}</span>
  <a href=\"{next}\" aria-label=\"next {lname}\">later →</a>
</div>
<p class=\"rv-crumbs\">{crumbs}{up_link} · <a href=\"{today_level}\">today</a></p>
{svg}
<p class=\"hint\">{how} the small circle in each slice is its own {grand}, filled where something is on. times are laid out at {zone}.</p>
<h2>{events_heading}</h2>
{events}",
        sealed = super::sealed_cal::banner(db, sess).await?,
        handle = esc(&sess.handle),
        feed_hint = FEED_HINT,
        today_href = href(Level::Year, now, off),
        prev = href(p.level, prev_t, off),
        next = href(p.level, end, off),
        lname = p.level.name(),
        title_html = esc(&title),
        crumbs = crumbs.join(" › "),
        today_level = href(p.level, now, off),
        how = match p.level {
            Level::Year => "each slice is a month; choose one to zoom in.",
            Level::Month => "each slice is a week; choose one to zoom in.",
            Level::Week => "each slice is a day; choose one to zoom in.",
            Level::Day => "each slice is an hour, midnight at the top; the arcs inside are events.",
        },
        grand = match p.level {
            Level::Year => "weeks",
            Level::Month => "days",
            Level::Week => "hours",
            Level::Day => "quarter hours",
        },
        events_heading = match p.level {
            Level::Day => "on this day",
            Level::Week => "this week",
            Level::Month => "this month",
            Level::Year => "this year",
        },
    );
    Ok(super::super::doc(
        "calendar",
        &body,
        StatusCode::OK,
        Some(sess),
        TZ_SCRIPT,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_year_is_twelve_months_end_to_end() {
        let p = place(Level::Year, jsdate::utc(2026, 5, 9, 12, 0, 0), 0);
        let s = segments(p, 0);
        assert_eq!(s.len(), 12);
        assert_eq!(s[0].start, jsdate::utc(2026, 0, 1, 0, 0, 0));
        assert_eq!(s[11].end, jsdate::utc(2027, 0, 1, 0, 0, 0));
        assert!(s.windows(2).all(|w| w[0].end == w[1].start));
    }

    #[test]
    fn a_months_weeks_are_clipped_to_it_and_follow_the_week_start() {
        // November 2026 starts on a Sunday and has 30 days.
        let p = place(Level::Month, jsdate::utc(2026, 10, 17, 0, 0, 0), 0);
        let s = segments(p, 0);
        let days: Vec<i64> = s.iter().map(|x| (x.end - x.start) / DAY).collect();
        assert_eq!(days, [7, 7, 7, 7, 2]);
        // Weeks from Monday: the 1st (a Sunday) is a week of its own.
        let s = segments(p, 1);
        let days: Vec<i64> = s.iter().map(|x| (x.end - x.start) / DAY).collect();
        assert_eq!(days, [1, 7, 7, 7, 7, 1]);
        assert_eq!(days.iter().sum::<i64>(), 30);
    }

    #[test]
    fn a_week_starts_on_the_members_day() {
        // Wednesday 2026-11-04 → Monday the 2nd with a Monday start, Sunday the 1st by default.
        let t = jsdate::utc(2026, 10, 4, 15, 0, 0);
        assert_eq!(
            place(Level::Week, t, 1).start,
            jsdate::utc(2026, 10, 2, 0, 0, 0)
        );
        assert_eq!(
            place(Level::Week, t, 0).start,
            jsdate::utc(2026, 10, 1, 0, 0, 0)
        );
        assert_eq!(segments(place(Level::Week, t, 1), 1).len(), 7);
    }

    #[test]
    fn a_day_is_twenty_four_hours_with_quarters_inside() {
        let p = place(Level::Day, jsdate::utc(2026, 10, 4, 15, 30, 0), 0);
        let s = segments(p, 0);
        assert_eq!(s.len(), 24);
        let q = sub_spans(Level::Day, s[13], 0);
        assert_eq!(q.len(), 4);
        assert_eq!(q[0].start, jsdate::utc(2026, 10, 4, 13, 0, 0));
    }

    #[test]
    fn little_circles_hold_the_next_level_down() {
        let p = place(Level::Year, jsdate::utc(2026, 0, 1, 0, 0, 0), 0);
        let feb = segments(p, 0)[1];
        // February 2026 starts on a Sunday: four whole weeks.
        assert_eq!(sub_spans(Level::Year, feb, 0).len(), 4);
        let w = segments(place(Level::Month, feb.start, 0), 0)[0];
        assert_eq!(sub_spans(Level::Month, w, 0).len(), 7);
        let d = segments(place(Level::Week, feb.start, 0), 0)[0];
        assert_eq!(sub_spans(Level::Week, d, 0).len(), 24);
    }

    #[test]
    fn sectors_use_the_large_arc_only_past_half() {
        assert!(sector(0.0, 0.0, 10.0, 20.0, 0.0, 0.25).contains(" 0 0 1 "));
        assert!(sector(0.0, 0.0, 10.0, 20.0, 0.0, 0.75).contains(" 0 1 1 "));
        // A whole circle is two half arcs, not a zero-length arc.
        let whole = sector(0.0, 0.0, 0.0, 20.0, 0.0, 1.0);
        assert_eq!(whole.matches('A').count(), 2);
        assert!(!whole.contains("NaN"));
    }

    fn ev(title: &str) -> Ev {
        Ev {
            id: 7,
            project: String::new(),
            title: title.into(),
            descr: String::new(),
            location: String::new(),
            starts_at: 0,
            ends_at: None,
            visibility: String::new(),
            chat_url: String::new(),
            uid: String::new(),
            kind: String::new(),
            recurrence: None,
        }
    }

    #[test]
    fn titles_are_escaped_in_labels_and_tooltips() {
        let p = place(Level::Day, jsdate::utc(2026, 10, 3, 0, 0, 0), 0);
        let h = Hit {
            start: p.start + 18 * 3600,
            end: p.start + 19 * 3600,
            ev: ev("a <b> & \"c\""),
        };
        let svg = ring(p, &[h], 0, 0, true, 0);
        assert!(
            svg.contains("aria-label=\"a &lt;b&gt; &amp; &quot;c&quot;, 18:00 to 19:00\""),
            "{svg}"
        );
        assert!(!svg.contains("<b>"));
    }

    #[test]
    fn an_event_touches_the_spans_it_overlaps() {
        let ev = Ev {
            id: 1,
            project: String::new(),
            title: String::new(),
            descr: String::new(),
            location: String::new(),
            starts_at: 0,
            ends_at: None,
            visibility: String::new(),
            chat_url: String::new(),
            uid: String::new(),
            kind: String::new(),
            recurrence: None,
        };
        let h = Hit {
            start: 3600,
            end: 3 * 3600,
            ev: ev.clone(),
        };
        assert!(h.touches(Span {
            start: 0,
            end: 3601
        }));
        assert!(!h.touches(Span {
            start: 0,
            end: 3600
        }));
        assert!(!h.touches(Span {
            start: 3 * 3600,
            end: 4 * 3600
        }));
        let point = Hit {
            start: 3600,
            end: 3600,
            ev,
        };
        assert!(point.touches(Span {
            start: 3600,
            end: 7200
        }));
        assert!(!point.touches(Span {
            start: 0,
            end: 3600
        }));
    }
}
