//! Lexical scoring and rank fusion.
//!
//! Scores order results. They are not probabilities and are not shown.

use std::collections::{HashMap, HashSet};

/// Lowercased words. `pkWash-2` gives `pkwash-2`, `pkwash` and `2`, so
/// identifiers match whole and in part.
pub fn tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for word in text.split(|c: char| !(c.is_alphanumeric() || c == '-' || c == '_')) {
        let word = word.trim_matches(['-', '_']).to_lowercase();
        if word.is_empty() {
            continue;
        }
        if word.contains(['-', '_']) {
            out.extend(
                word.split(['-', '_'])
                    .filter(|p| !p.is_empty())
                    .map(str::to_owned),
            );
        }
        out.push(word);
    }
    out
}

/// In-memory BM25 over documents numbered in insertion order.
#[derive(Debug, Default)]
pub struct Bm25 {
    postings: HashMap<String, Vec<(u32, u32)>>,
    lengths: Vec<u32>,
    total: u64,
}

impl Bm25 {
    pub fn add(&mut self, text: &str) -> usize {
        let doc = self.lengths.len() as u32;
        let words = tokens(text);
        let mut counts: HashMap<String, u32> = HashMap::new();
        for w in &words {
            *counts.entry(w.clone()).or_default() += 1;
        }
        for (w, n) in counts {
            self.postings.entry(w).or_default().push((doc, n));
        }
        self.lengths.push(words.len() as u32);
        self.total += words.len() as u64;
        doc as usize
    }

    /// Best `limit` documents that `keep` accepts, best first, ties by number.
    pub fn search(
        &self,
        query: &str,
        limit: usize,
        keep: impl Fn(usize) -> bool,
    ) -> Vec<(usize, f64)> {
        const K1: f64 = 1.2;
        const B: f64 = 0.75;
        let n = self.lengths.len() as f64;
        let average = (self.total as f64 / n.max(1.0)).max(1.0);
        let mut scores: HashMap<u32, f64> = HashMap::new();
        for term in tokens(query).into_iter().collect::<HashSet<_>>() {
            let Some(list) = self.postings.get(&term) else {
                continue;
            };
            let df = list.len() as f64;
            let idf = (1.0 + (n - df + 0.5) / (df + 0.5)).ln();
            for &(doc, tf) in list {
                if !keep(doc as usize) {
                    continue;
                }
                let tf = f64::from(tf);
                let length = f64::from(self.lengths[doc as usize]) / average;
                *scores.entry(doc).or_default() +=
                    idf * tf * (K1 + 1.0) / (tf + K1 * (1.0 - B + B * length));
            }
        }
        let mut hits: Vec<_> = scores.into_iter().map(|(d, s)| (d as usize, s)).collect();
        hits.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        hits.truncate(limit);
        hits
    }
}

/// Reciprocal rank fusion with weights. Input lists are best first.
pub fn fuse<K: Clone + Eq + std::hash::Hash + Ord>(lists: &[(f64, &[K])]) -> Vec<(K, f64)> {
    const K0: f64 = 60.0;
    let mut scores: HashMap<K, f64> = HashMap::new();
    for (weight, list) in lists {
        for (rank, key) in list.iter().enumerate() {
            *scores.entry(key.clone()).or_default() += weight / (K0 + rank as f64 + 1.0);
        }
    }
    let mut out: Vec<_> = scores.into_iter().collect();
    out.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers_match_whole_and_in_part() {
        assert_eq!(
            tokens("Wet-on-wet, pkWash!"),
            ["wet", "on", "wet", "wet-on-wet", "pkwash"]
        );
    }

    #[test]
    fn rare_words_beat_common_ones_and_filters_apply() {
        let mut index = Bm25::default();
        for t in ["paint a wall", "paint a watercolor wash", "paint a door"] {
            index.add(t);
        }
        assert_eq!(index.search("paint watercolor", 3, |_| true)[0].0, 1);
        assert!(index.search("watercolor", 3, |d| d != 1).is_empty());
        assert!(index.search("sculpture", 3, |_| true).is_empty());
    }

    #[test]
    fn fusion_rewards_agreement() {
        let fused = fuse(&[(1.0, &["a", "b", "c"][..]), (1.0, &["b", "d"][..])]);
        assert_eq!(fused[0].0, "b");
    }
}
