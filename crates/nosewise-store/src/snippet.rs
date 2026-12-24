//! Short extracts for search results.

use std::collections::HashSet;

use nosewise_core::rank::tokens;

pub const SNIPPET_CHARS: usize = 240;
/// Records can be megabytes. Look for the best place only this far.
const MAX_WORDS: usize = 4_000;

/// About `SNIPPET_CHARS` characters of `text`, whole words, from the place
/// that shares most with `query`. Runs of white space become one space.
pub fn snippet(text: &str, query: &HashSet<String>) -> String {
    let words: Vec<(&str, usize)> = text
        .split_whitespace()
        .take(MAX_WORDS)
        .map(|w| (w, w.chars().count()))
        .collect();
    // Two characters are for the marks at the ends.
    let room = SNIPPET_CHARS - 2;
    let found: Vec<HashSet<String>> = words
        .iter()
        .map(|(w, _)| {
            tokens(w)
                .into_iter()
                .filter(|t| query.contains(t))
                .collect()
        })
        .collect();

    // Long words say more than short ones: a stand-in for a stop list.
    // Score, first word, and characters up to the last word that counted.
    let mut best = (0, 0, 0);
    for start in (0..words.len()).filter(|&i| !found[i].is_empty()) {
        let end = window_end(&words, start, room).max(start + 1);
        let mut seen = HashSet::new();
        let (mut score, mut used, mut span) = (0, 0, 0);
        for (tokens, word) in found[start..end].iter().zip(&words[start..end]) {
            used += word.1 + 1;
            for t in tokens.iter().filter(|t| seen.insert(*t)) {
                score += t.chars().count();
                span = used;
            }
        }
        if score > best.0 {
            best = (score, start, span);
        }
    }
    // Some words before the match, more if the text ends soon after it, but
    // not so many that a matching word falls out at the end.
    let mut start = best.1;
    let after = words[start..].iter().map(|w| w.1 + 1).sum::<usize>();
    let mut lead = (room / 5)
        .max(room.saturating_sub(after))
        .min(room.saturating_sub(best.2));
    while start > 0 && words[start - 1].1 < lead {
        lead -= words[start - 1].1 + 1;
        start -= 1;
    }

    let end = window_end(&words, start, room);
    let mut out = String::new();
    if start > 0 {
        out.push('…');
    }
    if end == start {
        // One word longer than the room.
        let word = words.get(start).map_or("", |w| w.0);
        out.extend(word.chars().take(room));
    } else {
        let part: Vec<&str> = words[start..end].iter().map(|w| w.0).collect();
        out.push_str(&part.join(" "));
    }
    if end < words.len() || words.len() == MAX_WORDS {
        out.push('…');
    }
    out
}

/// End of the longest run of words from `start` that fits.
fn window_end(words: &[(&str, usize)], start: usize, room: usize) -> usize {
    let mut used = 0;
    let mut end = start;
    while let Some((_, length)) = words.get(end) {
        used += length + usize::from(end > start);
        if used > room {
            break;
        }
        end += 1;
    }
    end
}

/// At most `max` characters, cut at a word if there is one.
pub fn clip(text: &str, max: usize) -> String {
    let Some((end, _)) = text.char_indices().nth(max) else {
        return text.to_owned();
    };
    let last = text[..end].char_indices().next_back().map_or(0, |(i, _)| i);
    let kept = &text[..last];
    let kept = match kept.rfind(char::is_whitespace) {
        Some(i) if i > 0 => &kept[..i],
        _ => kept,
    };
    format!("{}…", kept.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(text: &str, query: &str) -> String {
        let s = snippet(text, &tokens(query).into_iter().collect());
        assert!(s.chars().count() <= SNIPPET_CHARS, "{}", s.chars().count());
        s
    }

    #[test]
    fn short_text_is_whole() {
        assert_eq!(of("Let the\n  dough rise.", "dough"), "Let the dough rise.");
        assert_eq!(of("", "dough"), "");
    }

    #[test]
    fn long_text_is_cut_at_words_near_the_match() {
        let text = format!(
            "{}the dough doubles{}",
            "a filler ".repeat(100),
            " tail".repeat(100)
        );
        let s = of(&text, "a dough that doubles");
        assert!(s.contains("the dough doubles"), "{s}");
        assert!(s.starts_with('…') && s.ends_with('…'));
        let inner = s.trim_matches('…');
        assert!(
            inner
                .split(' ')
                .all(|w| ["a", "filler", "the", "dough", "doubles", "tail"].contains(&w)),
            "{s}"
        );
        // A match at the very end still gets a full extract.
        assert!(
            of(&format!("{}dough", "filler ".repeat(100)), "dough")
                .chars()
                .count()
                > 200
        );
    }

    #[test]
    fn text_without_spaces_is_cut_between_characters() {
        let s = of(&"日本語".repeat(300), "x");
        assert!(s.starts_with("日本語") && s.ends_with('…'));
        assert!(of(&format!("intro {}", "🙂".repeat(900)), "intro").starts_with("intro"));
        assert!(of(&format!("{} dough", "é".repeat(900)), "dough").contains("dough"));
    }

    #[test]
    fn clip_keeps_words() {
        assert_eq!(clip("one two three", 20), "one two three");
        assert_eq!(clip("one two three", 9), "one two…");
        assert_eq!(clip("日本語日本語", 3), "日本…");
    }
}
