//! Sizes, ids and small pieces of text.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use nosewise_core::collection::{MAX_ID_BYTES, sha256_hex};

/// A record's title and text must fit a model that reads 512 tokens.
pub const MAX_WORDS: usize = 350;
pub const MAX_TOKENS: usize = 440;
/// Bytes. Even as single symbols this fits under the longest title.
const LONG_WORD: usize = 150;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Size {
    pub words: usize,
    pub tokens: usize,
}

impl Size {
    /// Words by whitespace, and a rough upper estimate of word-piece tokens:
    /// each symbol counts, and long words count more than once. Code has far
    /// more tokens than words.
    pub fn of(text: &str) -> Self {
        let mut tokens = 0;
        let mut run = 0;
        for c in text.chars() {
            if c.is_ascii_alphanumeric() {
                // One token, and one more for every three characters after six.
                run += 1;
                tokens += usize::from(run == 1 || (run > 6 && run % 3 == 1));
            } else {
                run = 0;
                tokens += usize::from(!c.is_whitespace());
            }
        }
        Size {
            words: text.split_whitespace().count(),
            tokens,
        }
    }

    pub fn plus(self, other: Size) -> Self {
        Size {
            words: self.words + other.words,
            tokens: self.tokens + other.tokens,
        }
    }

    pub fn fits(self) -> bool {
        self.words <= MAX_WORDS && self.tokens <= MAX_TOKENS
    }
}

/// Cuts text that does not fit after sentences, or after words if a sentence
/// does not fit either. Returns byte ranges that cover the text.
pub fn cut_long(text: &str, title: Size) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut used = title;
    // Pieces end after a sentence; a sentence that is too long ends after words.
    let mut pieces: Vec<&str> = Vec::new();
    for sentence in text.split_inclusive(". ") {
        if title.plus(Size::of(sentence)).fits() {
            pieces.push(sentence);
        } else {
            for word in sentence.split_inclusive(char::is_whitespace) {
                // A single huge word is cut anywhere.
                let mut rest = word;
                while rest.len() > LONG_WORD {
                    let mut at = LONG_WORD;
                    while !rest.is_char_boundary(at) {
                        at -= 1;
                    }
                    pieces.push(&rest[..at]);
                    rest = &rest[at..];
                }
                pieces.push(rest);
            }
        }
    }
    let mut end = 0;
    for piece in pieces {
        let size = Size::of(piece);
        if end > start && !used.plus(size).fits() {
            out.push(start..end);
            start = end;
            used = title;
        }
        used = used.plus(size);
        end += piece.len();
    }
    if end > start {
        out.push(start..end);
    }
    out
}

/// Text that fits, and the units it was made from.
#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    pub text: String,
    pub units: Range<usize>,
}

/// Joins units into texts that fit under `title`, keeping the order. Units
/// that do not fit are cut.
pub fn pack(title: &str, units: &[String], separator: &str) -> Vec<Piece> {
    let title = Size::of(title);
    let mut out: Vec<Piece> = Vec::new();
    let mut used = title;
    for (i, unit) in units.iter().enumerate() {
        let unit = unit.trim();
        for range in cut_long(unit, title) {
            let text = unit[range].trim();
            let size = Size::of(text);
            match out.last_mut() {
                Some(last) if used.plus(size).fits() => {
                    last.text.push_str(separator);
                    last.text.push_str(text);
                    last.units.end = i + 1;
                    used = used.plus(size);
                }
                _ => {
                    out.push(Piece {
                        text: text.to_owned(),
                        units: i..i + 1,
                    });
                    used = title.plus(size);
                }
            }
        }
    }
    out
}

/// The first `max` characters, cut after a word.
pub fn clip(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        None => text.to_owned(),
        Some((at, _)) => {
            let head = &text[..at];
            format!("{}...", head.rsplit_once(' ').map_or(head, |(a, _)| a))
        }
    }
}

/// The first `max` characters, cut after a sentence or a word.
pub fn shorten(text: &str, max: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let Some((limit, _)) = text.char_indices().nth(max) else {
        return text;
    };
    let head = &text[..limit];
    match head.rfind(". ") {
        Some(at) if at > limit / 3 => head[..=at].to_owned(),
        _ => clip(&text, max),
    }
}

/// Lowercase ASCII letters and digits joined with `-`, at most `max` bytes. If
/// that leaves out other letters, a hash of the text is added.
pub fn slug(text: &str, max: usize) -> String {
    let mut out = String::new();
    for word in text
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
    {
        let word = word.to_lowercase();
        if out.len() + word.len() + 1 > max {
            break;
        }
        if !out.is_empty() {
            out.push('-');
        }
        out.push_str(&word);
    }
    if out.is_empty() {
        out.push_str("section");
    }
    if text.chars().any(|c| !c.is_ascii() && c.is_alphanumeric()) {
        out = format!("{out}-{}", short_hash(text));
    }
    out
}

fn short_hash(text: &str) -> String {
    sha256_hex(text.as_bytes())[..8].to_owned()
}

/// Turns a path into an ASCII id of at most half the allowed length. A hash
/// follows if letters were lost.
pub fn id_from_path(path: &str) -> String {
    let id = path
        .chars()
        .map(|c| match c.is_ascii_alphanumeric() || "._-/".contains(c) {
            true => c,
            false => '-',
        })
        .collect::<String>()
        .replace("..", "--");
    let parts = id.split('/').map(|p| match p {
        "" | "." => "-",
        _ => p,
    });
    let id = parts.collect::<Vec<_>>().join("/");
    let max = MAX_ID_BYTES / 2;
    if id.len() <= max && path.is_ascii() {
        return id;
    }
    let kept = &id[..id.len().min(max - 9)];
    format!("{kept}-{}", short_hash(path))
}

/// Hands out ids once each, adding `-2`, `-3` and so on to repeats.
#[derive(Debug, Default)]
pub struct Ids {
    used: HashSet<String>,
    repeats: HashMap<String, usize>,
}

impl Ids {
    pub fn take(&mut self, id: &str) -> String {
        let mut candidate = id.to_owned();
        while !self.used.insert(candidate.clone()) {
            let n = self.repeats.entry(id.to_owned()).or_insert(1);
            *n += 1;
            candidate = format!("{id}-{n}");
        }
        candidate
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_cover_the_text_and_fit() {
        let sentences = "One short sentence here. ".repeat(300);
        let word = "x".repeat(20_000);
        let words = "word ".repeat(2000);
        for text in [sentences, word, words] {
            let ranges = cut_long(&text, Size::default());
            assert!(ranges.len() > 1);
            let mut at = 0;
            for r in ranges {
                assert_eq!(r.start, at);
                assert!(Size::of(&text[r.clone()]).fits());
                at = r.end;
            }
            assert_eq!(at, text.len());
        }
    }

    #[test]
    fn packing_keeps_units_whole_when_it_can() {
        let unit = "seven plain words are in this unit".to_owned();
        let packed = pack("title", &vec![unit.clone(); 120], "\n");
        assert!(packed.len() > 1);
        for p in &packed {
            assert!(Size::of(&p.text).fits());
            assert!(p.text.lines().all(|l| l == unit));
            assert_eq!(p.text.lines().count(), p.units.len());
        }
    }

    #[test]
    fn ids_are_valid_and_unique() {
        let mut ids = Ids::default();
        assert_eq!(ids.take("a-2"), "a-2");
        assert_eq!(ids.take("a"), "a");
        assert_eq!(ids.take("a"), "a-3");
        for path in [
            "a b/c:d.md",
            "a...b",
            "/a/./b/",
            "",
            "名前",
            &"é/".repeat(300),
        ] {
            assert!(nosewise_core::collection::valid_id(&id_from_path(path)));
            assert!(!id_from_path(path).contains(".."));
        }
        assert_eq!(slug("Ad-hoc `as_`, C++!", 60), "ad-hoc-as_-c");
        assert_eq!(slug("!!!", 60), "section");
        assert_eq!(id_from_path("a/b-c.d"), "a/b-c.d");
        assert_ne!(id_from_path("名"), id_from_path("前"));
        assert!(slug("Café au lait", 60).starts_with("caf-au-lait-"));
        assert_ne!(slug("名", 60), slug("前", 60));
    }

    #[test]
    fn shorten_prefers_a_sentence() {
        assert_eq!(shorten("One two. Three four five", 14), "One two.");
        assert_eq!(shorten("abcdef ghijkl", 9), "abcdef...");
        assert_eq!(shorten("short\n text", 40), "short text");
    }
}
