//! Limits on what one answer can hold. Collections are untrusted, and the
//! format allows a single resource many times what an agent should read.

use nosewise_core::collection::{Requirement, Resource};
use nosewise_core::search::{Compatibility, Description, SearchResponse};
use serde::Serialize;
use serde_json::json;

/// 48 kB. Claude Code writes a result over 50,000 characters to a file.
pub const MAX_SEARCH_TOKENS: usize = 12_000;

const SUMMARY: usize = 4_000;
const USAGE: usize = 8_000;
const EXT: usize = 4_000;
const LABEL: usize = 200;
const LABELS: usize = 20;
const EVIDENCE: usize = 300;
const FILES: usize = 10_000;
/// About 25. Edges from the resource come first, so what goes is mostly which
/// others use a popular one.
const EDGES: usize = 4_000;

const CUT: &str = "... [cut]";

/// At most `bytes` long, with a mark if something was cut.
pub fn clip(s: &str, bytes: usize) -> String {
    if s.len() <= bytes {
        return s.to_owned();
    }
    let end = s.floor_char_boundary(bytes.saturating_sub(CUT.len()));
    format!("{}{CUT}", &s[..end])
}

fn shorten(s: &mut String, bytes: usize) {
    if s.len() > bytes {
        *s = clip(s, bytes);
    }
}

/// The store limits the rest of a hit, and the budget their number.
pub fn limit_search(r: &mut SearchResponse) {
    for hit in &mut r.hits {
        for label in [&mut hit.version, &mut hit.license].into_iter().flatten() {
            shorten(label, LABEL);
        }
        if let Compatibility::Unknown { requires } = &mut hit.compatibility {
            limit_requires(requires);
        }
    }
}

pub fn limit_description(d: &mut Description) {
    limit_resource(&mut d.resource);
    for edge in &mut d.edges {
        shorten(&mut edge.evidence, EVIDENCE);
    }
    d.truncated |= keep(&mut d.files, FILES) | keep(&mut d.edges, EDGES);
}

fn limit_resource(r: &mut Resource) {
    shorten(&mut r.summary, SUMMARY);
    for label in [&mut r.version, &mut r.license].into_iter().flatten() {
        shorten(label, LABEL);
    }
    limit_requires(&mut r.requires);
    if r.tags.len() > LABELS {
        let more = r.tags.len() - LABELS;
        r.tags.truncate(LABELS);
        r.tags.push(format!("... [{more} more]"));
    }
    r.tags.iter_mut().for_each(|t| shorten(t, LABEL));

    let mut room = USAGE;
    let lines = r.usage.len();
    for line in &mut r.usage {
        shorten(line, room);
        room = room.saturating_sub(line.len());
    }
    r.usage.retain(|line| line != CUT);
    if r.usage.len() < lines {
        r.usage.push(CUT.into());
    }

    let ext = bytes(&r.ext);
    if ext > EXT {
        r.ext = [("cut".to_owned(), json!(format!("{ext} bytes left out")))].into();
    }
}

fn limit_requires(requires: &mut Vec<Requirement>) {
    if requires.len() > LABELS {
        let more = requires.len() - LABELS;
        requires.truncate(LABELS);
        requires.push(Requirement {
            runtime: format!("... [{more} more]"),
            version: "*".into(),
        });
    }
    for r in requires {
        shorten(&mut r.runtime, LABEL);
        shorten(&mut r.version, LABEL);
    }
}

/// Keeps the first items that fit. True if some did not.
fn keep<T: Serialize>(items: &mut Vec<T>, room: usize) -> bool {
    let mut used = 0;
    let fit = items
        .iter()
        .take_while(|item| {
            used += bytes(item) + 1;
            used <= room
        })
        .count();
    let cut = fit < items.len();
    items.truncate(fit);
    cut
}

fn bytes(v: &impl Serialize) -> usize {
    serde_json::to_vec(v).map_or(usize::MAX / 2, |v| v.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_cuts_between_characters_and_says_so() {
        assert_eq!(clip("short", 5), "short");
        let cut = clip(&"é".repeat(100), 20);
        assert!(cut.len() <= 20 && cut.ends_with(CUT), "{cut}");
    }

    #[test]
    fn long_usage_is_cut_and_short_usage_is_not() {
        let mut r = Resource {
            usage: vec!["a".repeat(USAGE - 10), "b".repeat(100), "c".into()],
            ..Default::default()
        };
        limit_resource(&mut r);
        assert_eq!(r.usage.len(), 3, "{:?}", &r.usage[1..]);
        assert!(r.usage.iter().map(String::len).sum::<usize>() <= USAGE + CUT.len());
        assert_eq!(r.usage[2], CUT);

        let mut r = Resource {
            usage: vec!["load it".into()],
            ..Default::default()
        };
        limit_resource(&mut r);
        assert_eq!(r.usage, ["load it"]);
    }
}
