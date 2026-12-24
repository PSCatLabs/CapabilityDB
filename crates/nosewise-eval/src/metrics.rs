//! The metrics of `eval/README.md`.

use std::collections::{BTreeMap, HashMap};

use nosewise_core::search::SearchResponse;
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub struct Query {
    pub id: String,
    pub category: String,
    pub query: String,
    pub split: String,
    #[serde(default)]
    pub runtimes: BTreeMap<String, String>,
    #[serde(default)]
    pub collections: Vec<String>,
    #[serde(default)]
    pub kinds: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    pub relevant: Vec<Label>,
    #[serde(default)]
    pub excluded: Vec<String>,
    #[serde(default)]
    pub evidence: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Label {
    #[serde(rename = "ref")]
    pub reference: String,
    pub grade: u32,
}

/// Scores of one query that has at least one relevant ref.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Score {
    pub recall5: f64,
    pub mrr10: f64,
    pub ndcg10: f64,
    pub evidence5: Option<f64>,
}

impl Query {
    pub fn score(&self, response: &SearchResponse) -> Option<Score> {
        if self.relevant.is_empty() {
            return None;
        }
        let grades: HashMap<&str, u32> = self
            .relevant
            .iter()
            .map(|l| (l.reference.as_str(), l.grade))
            .collect();
        let got: Vec<u32> = response
            .hits
            .iter()
            .take(10)
            .map(|h| grades.get(h.reference.as_str()).copied().unwrap_or(0))
            .collect();
        let good = self.relevant.iter().filter(|l| l.grade >= 2).count();
        let found = got.iter().take(5).filter(|g| **g >= 2).count();
        let first = got.iter().position(|g| *g == 3);
        let mut best: Vec<u32> = grades.into_values().collect();
        best.sort_by(|a, b| b.cmp(a));
        best.truncate(10);
        let evidence5 = (!self.evidence.is_empty()).then(|| {
            let shown = response.hits.iter().take(5).zip(&got).any(|(hit, grade)| {
                *grade == 3
                    && hit
                        .matches
                        .iter()
                        .any(|m| self.evidence.iter().any(|name| has_word(&m.title, name)))
            });
            f64::from(u8::from(shown))
        });
        Some(Score {
            recall5: found as f64 / good.clamp(1, 5) as f64,
            mrr10: first.map_or(0.0, |i| 1.0 / (i + 1) as f64),
            ndcg10: dcg(&got) / dcg(&best),
            evidence5,
        })
    }

    /// For version queries without a relevant ref: what must be left out is.
    pub fn version_pass(&self, response: &SearchResponse) -> bool {
        response.incompatible >= 1
            && !response
                .hits
                .iter()
                .any(|h| self.excluded.contains(&h.reference))
    }
}

fn dcg(grades: &[u32]) -> f64 {
    grades
        .iter()
        .enumerate()
        .map(|(i, g)| (2f64.powi(*g as i32) - 1.0) / (i as f64 + 2.0).log2())
        .sum()
}

fn has_word(text: &str, word: &str) -> bool {
    let (text, word) = (text.to_lowercase(), word.to_lowercase());
    let part = |c: char| c.is_alphanumeric() || c == '-' || c == '_';
    text.match_indices(&word).any(|(at, found)| {
        !text[..at].ends_with(part) && !text[at + found.len()..].starts_with(part)
    })
}

#[cfg(test)]
mod tests {
    use nosewise_core::search::{Compatibility, Hit, Match, Via};

    use super::*;

    fn response(refs: &[&str]) -> SearchResponse {
        SearchResponse {
            hits: refs
                .iter()
                .map(|r| Hit {
                    reference: (*r).into(),
                    kind: "k".into(),
                    title: "t".into(),
                    summary: String::new(),
                    version: None,
                    license: None,
                    compatibility: Compatibility::Unstated,
                    matches: vec![Match {
                        role: "api".into(),
                        title: "pkwet (procedure)".into(),
                        snippet: String::new(),
                        via: vec![Via::Meaning],
                        content: None,
                    }],
                })
                .collect(),
            ..Default::default()
        }
    }

    fn query(json: &str) -> Query {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn worked_example() {
        let q = query(
            r#"{"id":"x","category":"task","query":"q","split":"tune","evidence":["pkwet"],
            "relevant":[{"ref":"a","grade":3},{"ref":"b","grade":2},{"ref":"c","grade":1}]}"#,
        );
        let s = q.score(&response(&["z", "a", "c"])).unwrap();
        assert_eq!((s.recall5, s.mrr10, s.evidence5), (0.5, 0.5, Some(1.0)));
        let got = 7.0 / 3f64.log2() + 1.0 / 2.0;
        let best = 7.0 + 3.0 / 3f64.log2() + 1.0 / 2.0;
        assert!((s.ndcg10 - got / best).abs() < 1e-12);
        assert_eq!(q.score(&response(&["a", "b", "c"])).unwrap().ndcg10, 1.0);
        assert_eq!(q.score(&response(&[])).unwrap().ndcg10, 0.0);
    }

    #[test]
    fn words_match_whole() {
        assert!(has_word("pkwet (procedure)", "PKWET"));
        assert!(!has_word("pkwetter", "pkwet"));
        assert!(!has_word("fp-map-indexed", "fp-map"));
    }

    #[test]
    fn version_queries_need_a_counted_exclusion() {
        let q = query(
            r#"{"id":"x","category":"version","query":"q","split":"tune","relevant":[],"excluded":["a"]}"#,
        );
        assert!(q.score(&response(&["b"])).is_none());
        let mut r = response(&["b"]);
        assert!(!q.version_pass(&r));
        r.incompatible = 1;
        assert!(q.version_pass(&r));
        r.hits.extend(response(&["a"]).hits);
        assert!(!q.version_pass(&r));
    }
}
