//! Chapters: the JSON file that `podcast:chapters` names. The pictures of chapters are left out,
//! because their host would see the listener (PODCASTS.md §5).

use serde::de::{IgnoredAny, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Chapter {
    /// Seconds from the start.
    pub start: f64,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub link: Option<String>,
}

const MOST: usize = 1000;

/// A value of the kind that we want, or anything else: one strange chapter doesn't lose the file.
#[derive(Deserialize)]
#[serde(untagged)]
enum Loose<T> {
    Is(T),
    Other(IgnoredAny),
}

impl<T> Default for Loose<T> {
    fn default() -> Self {
        Self::Other(IgnoredAny)
    }
}

impl<T> Loose<T> {
    fn get(self) -> Option<T> {
        match self {
            Self::Is(t) => Some(t),
            Self::Other(_) => None,
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Theirs {
    #[serde(rename = "startTime")]
    start: Loose<f64>,
    title: Loose<String>,
    url: Loose<String>,
    toc: Loose<bool>,
}

impl Theirs {
    fn chapter(self) -> Option<Chapter> {
        // `toc: false` is a change of the picture, not a chapter to jump to.
        if self.toc.get() == Some(false) {
            return None;
        }
        let start = (self.start.get()).filter(|s| (0.0..864_000.0).contains(s))?;
        let title = crate::notes::plain(&self.title.get()?, 300);
        let link = self.url.get().and_then(|u| crate::web_address(&u));
        (!title.is_empty()).then_some(Chapter { start, title, link })
    }
}

/// Reads the list one chapter at a time, so that a large file is never in memory as a tree.
struct List(Vec<Chapter>);

impl<'de> Deserialize<'de> for List {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Each;
        impl<'de> Visitor<'de> for Each {
            type Value = List;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a list of chapters")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<List, A::Error> {
                let mut all = Vec::new();
                while let Some(c) = seq.next_element::<Loose<Theirs>>()? {
                    if all.len() < MOST {
                        all.extend(c.get().and_then(Theirs::chapter));
                    }
                }
                Ok(List(all))
            }
        }
        d.deserialize_seq(Each)
    }
}

/// The chapters in order. `None` if this is not a file of chapters.
pub fn parse(bytes: &[u8]) -> Option<Vec<Chapter>> {
    #[derive(Deserialize)]
    struct File {
        chapters: List,
    }
    let mut all = serde_json::from_slice::<File>(bytes).ok()?.chapters.0;
    all.sort_by(|a, b| a.start.total_cmp(&b.start));
    Some(all)
}
