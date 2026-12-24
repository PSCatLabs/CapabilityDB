//! Speed on synthetic data. Not a benchmark of real collections: the vectors
//! are random, and the words are drawn evenly from a small list.
//!
//! `cargo test --release -p nosewise-store --test scale -- --ignored --nocapture`

mod common;

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use common::*;
use nosewise_core::collection::{Collection, Requirement};
use nosewise_core::embed::{EmbedError, Embedder, Space, StubEmbedder, normalize};
use nosewise_core::search::SearchRequest;
use nosewise_store::{Searcher, catalog_path};

struct Random(Space);

impl Random {
    fn vector(&self, text: &str) -> Result<Vec<f32>, EmbedError> {
        let hash = nosewise_core::collection::sha256_hex(text.as_bytes());
        let mut seed = Numbers(u64::from_str_radix(&hash[..16], 16).unwrap() | 1);
        normalize(
            (0..self.0.dimension)
                .map(|_| seed.next() as f32 / u64::MAX as f32 - 0.5)
                .collect(),
        )
    }
}

impl Embedder for Random {
    fn space(&self) -> &Space {
        &self.0
    }
    fn embed_documents(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
        texts.iter().map(|t| self.vector(t)).collect()
    }
    fn embed_query(&self, text: &str) -> Result<Vec<f32>, EmbedError> {
        self.vector(text)
    }
}

/// xorshift64*
struct Numbers(u64);

impl Numbers {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn words(&mut self, n: usize) -> String {
        let words: Vec<String> = (0..n)
            .map(|_| format!("w{}", self.next() % 5_000))
            .collect();
        words.join(" ")
    }
}

/// Ten records of 80 words for each resource; one resource in four needs a
/// newer runtime.
fn synthetic(records: usize) -> Collection {
    let mut numbers = Numbers(7);
    let mut c = collection("synthetic");
    for i in 0..records / 10 {
        let mut r = resource(
            &format!("r{i}"),
            if i % 3 == 0 { "skill" } else { "document" },
        );
        if i % 4 == 0 {
            r.requires = vec![Requirement {
                runtime: "node".into(),
                version: ">=22".into(),
            }];
        }
        for j in 0..10 {
            c.records
                .push(record(&format!("r{i}#{j}"), &r.id, &numbers.words(80)));
        }
        c.resources.push(r);
    }
    c
}

fn percentiles(mut times: Vec<Duration>) -> String {
    times.sort();
    let at = |p: usize| times[(times.len() * p).div_ceil(100) - 1].as_secs_f64() * 1e3;
    format!("p50 {:.1} ms, p95 {:.1} ms", at(50), at(95))
}

#[test]
#[ignore = "slow; run in release"]
fn synthetic_scale() {
    let space = Space {
        dimension: 384,
        model: "random".into(),
        ..StubEmbedder::default().space().clone()
    };
    let e = Random(space);
    for records in [10_000, 100_000] {
        let dir = tempfile::tempdir().unwrap();
        let c = synthetic(records);
        let start = Instant::now();
        nosewise_store::import(dir.path(), &c, &e, &mut |_, _| {}).unwrap();
        let first = start.elapsed();
        let start = Instant::now();
        let report = nosewise_store::import(dir.path(), &c, &e, &mut |_, _| {}).unwrap();
        let again = start.elapsed();
        assert_eq!(report.embedded, 0);
        let start = Instant::now();
        let s = Searcher::open(dir.path()).unwrap();
        let open = start.elapsed();
        let size = std::fs::metadata(catalog_path(dir.path())).unwrap().len() / 1_000_000;
        println!(
            "SYNTHETIC {records} records x 384: import {first:.1?}, again {again:.1?}, open {open:.2?}, {size} MB"
        );

        let run = |label: &str, make: &dyn Fn(String) -> SearchRequest| {
            let mut numbers = Numbers(11);
            let times = (0..210)
                .map(|_| {
                    let r = make(numbers.words(8));
                    let start = Instant::now();
                    let answer = s.search(&r, &e).unwrap();
                    assert_eq!(answer.hits.len(), 5);
                    start.elapsed()
                })
                .skip(10)
                .collect();
            println!("  search, {label}: {}", percentiles(times));
        };
        run("no filter", &|q| ask(&q));
        run("kind and runtime", &|q| SearchRequest {
            kinds: vec!["skill".into()],
            runtimes: BTreeMap::from([("node".into(), "20.0.0".into())]),
            ..ask(&q)
        });
    }
}
