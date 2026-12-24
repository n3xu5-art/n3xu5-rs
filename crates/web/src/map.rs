//! Drawing a map (`docs/design/MAP-GAMES.md` §1, "a drawn map"): places at positions, the links
//! between them, and named groups of places, as one inline SVG. Conquest draws its territories
//! with it; anything else with places on a plane (Sneakernet drops and towers, a node map) uses
//! the same drawing rather than a second one.
//!
//! What it promises:
//!
//! - **Every place that does something is a link**, focusable with the keyboard, whose accessible
//!   name says the place, its state and what following the link does. A place that does nothing
//!   has a tooltip and no stop in the tab order.
//! - **Nothing is told by colour alone.** Each tone has its own outline (solid, dashed, dotted,
//!   double) and the legend says which is which; the page beside the map keeps its text lists.
//! - **Text is escaped here**, so callers pass plain words, never markup.
//! - **Coordinates are 0 to [`n3xu5_board::graph::MAX_POS`]**, `y` growing downward, as map files
//!   give them; the drawing fits the places, whatever part of that square they use.

use std::fmt::Write as _;

use crate::apps::esc;

/// How many tones there are: one per seat of the largest game, as distinct as outlines allow.
pub const TONES: u8 = 6;

/// A place on the map.
#[derive(Debug, Clone, Default)]
pub struct Place {
    pub x: u16,
    pub y: u16,
    /// Shown under the place.
    pub name: String,
    /// Shown inside the place: a short count, such as troops.
    pub count: Option<u32>,
    /// Who or what the place belongs to, as a tone from 0 to [`TONES`] - 1; `None` is unclaimed.
    pub tone: Option<u8>,
    /// The place's state in words, read with its name ("yours, 3 troops").
    pub state: String,
    /// Where following the place goes, and what that does in words ("attack from here").
    pub action: Option<(String, String)>,
    /// Drawn raised, as the place now chosen.
    pub chosen: bool,
}

/// Places that belong together, drawn as one shaded ground with its name.
#[derive(Debug, Clone, Default)]
pub struct Group {
    pub name: String,
    /// Indexes into [`Map::places`].
    pub places: Vec<usize>,
}

/// A whole map, ready to draw.
#[derive(Debug, Clone, Default)]
pub struct Map {
    /// Read first by a screen reader: what the map shows.
    pub title: String,
    pub places: Vec<Place>,
    /// Pairs of indexes into [`Map::places`].
    pub links: Vec<(usize, usize)>,
    pub groups: Vec<Group>,
    /// Each tone with the words for it, shown under the map.
    pub legend: Vec<(Option<u8>, String)>,
}

const PAD: i32 = 90;
const R: i32 = 30;

fn tone_class(tone: Option<u8>) -> String {
    match tone {
        Some(t) if t < TONES => format!("mp-t{t}"),
        _ => "mp-none".to_string(),
    }
}

impl Map {
    /// The map as one `<figure>`: the SVG, then the legend as a list.
    pub fn svg(&self) -> String {
        if self.places.is_empty() {
            return String::new();
        }
        let xs = self.places.iter().map(|p| i32::from(p.x));
        let ys = self.places.iter().map(|p| i32::from(p.y));
        let (x0, x1) = (xs.clone().min().unwrap_or(0), xs.max().unwrap_or(0));
        let (y0, y1) = (ys.clone().min().unwrap_or(0), ys.max().unwrap_or(0));
        let (vx, vy) = (x0 - PAD, y0 - PAD);
        let (vw, vh) = (x1 - x0 + 2 * PAD, y1 - y0 + 2 * PAD);

        // While some places can be acted on, the rest are drawn quieter, so the ones that do
        // something stand out.
        let acting = if self.places.iter().any(|p| p.action.is_some()) {
            " mp-acting"
        } else {
            ""
        };
        let mut s = String::new();
        let _ = write!(
            s,
            "<figure class=\"mp{acting}\"><svg viewBox=\"{vx} {vy} {vw} {vh}\" role=\"group\" aria-label=\"{}\">",
            esc(&self.title)
        );
        // Which group each place is in, so a link between groups is drawn as a crossing.
        let mut group_of: Vec<Option<usize>> = vec![None; self.places.len()];
        for (gi, g) in self.groups.iter().enumerate() {
            for &i in &g.places {
                if let Some(slot) = group_of.get_mut(i) {
                    *slot = Some(gi);
                }
            }
        }

        // Grounds under each group, then the group's name above its highest place.
        for g in &self.groups {
            let pts: Vec<(i32, i32)> = g
                .places
                .iter()
                .filter_map(|&i| self.places.get(i))
                .map(|p| (i32::from(p.x), i32::from(p.y)))
                .collect();
            let Some(n) = i32::try_from(pts.len()).ok().filter(|n| *n > 0) else {
                continue;
            };
            let cx = pts.iter().map(|p| p.0).sum::<i32>() / n;
            let cy = pts.iter().map(|p| p.1).sum::<i32>() / n;
            let far = pts
                .iter()
                .map(|&(x, y)| {
                    let (dx, dy) = (f64::from(x - cx), f64::from(y - cy));
                    (dx * dx + dy * dy).sqrt()
                })
                .fold(0.0_f64, f64::max);
            let r = far + f64::from(R) + 14.0;
            let top = pts.iter().map(|p| p.1).min().unwrap_or(cy);
            let _ = write!(
                s,
                "<circle class=\"mp-ground\" cx=\"{cx}\" cy=\"{cy}\" r=\"{r:.0}\"/>\
<text class=\"mp-group\" x=\"{cx}\" y=\"{}\" aria-hidden=\"true\">{}</text>",
                top - R - 34,
                esc(&g.name)
            );
        }

        for &(a, b) in &self.links {
            let (Some(p), Some(q)) = (self.places.get(a), self.places.get(b)) else {
                continue;
            };
            let between = !self.groups.is_empty() && group_of[a] != group_of[b];
            let _ = write!(
                s,
                "<line class=\"mp-link{}\" x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
                if between { " mp-across" } else { "" },
                p.x,
                p.y,
                q.x,
                q.y
            );
        }

        for p in &self.places {
            let class = format!(
                "mp-place {}{}",
                tone_class(p.tone),
                if p.chosen { " mp-chosen" } else { "" }
            );
            let count = p
                .count
                .map(|c| {
                    format!(
                        "<text class=\"mp-count\" x=\"{}\" y=\"{}\">{c}</text>",
                        p.x, p.y
                    )
                })
                .unwrap_or_default();
            let shape = format!(
                "<circle class=\"mp-disc\" cx=\"{x}\" cy=\"{y}\" r=\"{R}\"/>{count}\
<text class=\"mp-name\" x=\"{x}\" y=\"{ny}\">{name}</text>",
                x = p.x,
                y = p.y,
                ny = i32::from(p.y) + R + 26,
                name = esc(&p.name)
            );
            let said = if p.state.is_empty() {
                p.name.clone()
            } else {
                format!("{}: {}", p.name, p.state)
            };
            match &p.action {
                Some((href, what)) => {
                    let _ = write!(
                        s,
                        "<a class=\"{class} mp-act\" href=\"{}\" aria-label=\"{}\">{shape}</a>",
                        esc(href),
                        esc(&format!("{said}. {what}"))
                    );
                }
                None => {
                    let _ = write!(
                        s,
                        "<g class=\"{class}\"><title>{}</title>{shape}</g>",
                        esc(&said)
                    );
                }
            }
        }
        s.push_str("</svg>");

        if !self.legend.is_empty() {
            s.push_str("<figcaption><ul class=\"mp-legend\">");
            for (tone, words) in &self.legend {
                let _ = write!(
                    s,
                    "<li><svg viewBox=\"-20 -20 40 40\" aria-hidden=\"true\"><g class=\"mp-place {}\"><circle class=\"mp-disc\" r=\"14\"/></g></svg>{}</li>",
                    tone_class(*tone),
                    esc(words)
                );
            }
            s.push_str("</ul></figcaption>");
        }
        s.push_str("</figure>");
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two() -> Map {
        Map {
            title: "Two <places>".into(),
            places: vec![
                Place {
                    x: 100,
                    y: 100,
                    name: "a&b".into(),
                    count: Some(3),
                    tone: Some(0),
                    state: "yours".into(),
                    action: Some(("/go?x=1&y=2".into(), "place a troop".into())),
                    chosen: true,
                },
                Place {
                    x: 400,
                    y: 300,
                    name: "c".into(),
                    tone: Some(200),
                    ..Place::default()
                },
            ],
            links: vec![(0, 1), (0, 9)],
            groups: vec![Group {
                name: "g".into(),
                places: vec![0, 1, 7],
            }],
            legend: vec![(Some(0), "you".into()), (None, "nobody".into())],
        }
    }

    #[test]
    fn a_map_escapes_and_fits_its_places() {
        let s = two().svg();
        assert!(s.contains("viewBox=\"10 10 480 380\""), "{s}");
        assert!(s.contains("aria-label=\"Two &lt;places&gt;\""));
        assert!(s.contains("href=\"/go?x=1&amp;y=2\""));
        assert!(s.contains("aria-label=\"a&amp;b: yours. place a troop\""));
        assert!(s.contains("mp-t0 mp-chosen mp-act"));
        assert!(!s.contains("<places>"));
        assert!(!s.contains("a&b"));
        assert!(
            s.contains("class=\"mp mp-acting\""),
            "a place to act on quiets the rest"
        );
        assert!(
            s.contains("class=\"mp-link\""),
            "a link inside its group is plain"
        );
    }

    #[test]
    fn a_link_out_of_its_group_is_drawn_as_a_crossing() {
        let mut m = two();
        m.groups[0].places = vec![0];
        assert!(m.svg().contains("class=\"mp-link mp-across\""));
        m.groups.clear();
        assert!(
            !m.svg().contains("mp-across"),
            "with no groups, nothing is a crossing"
        );
    }

    #[test]
    fn out_of_range_tones_and_indexes_are_harmless() {
        let s = two().svg();
        // Tone 200 draws as unclaimed; link (0, 9) and group member 7 are skipped.
        assert!(s.contains("mp-place mp-none"));
        assert_eq!(s.matches("<line").count(), 1);
        assert_eq!(s.matches("mp-ground").count(), 1);
        // A place without an action is no link, and says itself in a tooltip.
        assert_eq!(s.matches("<a ").count(), 1);
        assert!(s.contains("<title>c</title>"));
    }

    #[test]
    fn an_empty_map_draws_nothing() {
        assert_eq!(Map::default().svg(), "");
    }
}
