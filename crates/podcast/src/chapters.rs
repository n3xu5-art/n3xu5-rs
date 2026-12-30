//! Chapters: the JSON file that `podcast:chapters` names. The pictures of chapters are left out,
//! because their host would see the listener (PODCASTS.md §5).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Chapter {
    /// Seconds from the start.
    pub start: f64,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub link: Option<String>,
}

const MOST: usize = 1000;

/// The chapters in order. `None` if this is not a file of chapters.
pub fn parse(bytes: &[u8]) -> Option<Vec<Chapter>> {
    let v: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let text = |c: &serde_json::Value, k: &str| c[k].as_str().map(str::to_string);
    let mut all: Vec<Chapter> = v["chapters"]
        .as_array()?
        .iter()
        // `toc: false` is a change of the picture, not a chapter to jump to.
        .filter(|c| c["toc"] != false)
        .filter_map(|c| {
            let start = c["startTime"]
                .as_f64()
                .filter(|s| (0.0..864_000.0).contains(s))?;
            let title = crate::notes::plain(&text(c, "title").unwrap_or_default(), 300);
            let link = text(c, "url").and_then(|u| crate::web_address(&u));
            (!title.is_empty()).then_some(Chapter { start, title, link })
        })
        .take(MOST)
        .collect();
    all.sort_by(|a, b| a.start.total_cmp(&b.start));
    Some(all)
}
