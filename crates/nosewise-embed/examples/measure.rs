//! Times the model on this machine:
//! `cargo run --release -p nosewise-embed --example measure -- <model folder> [query|batch]`
//!
//! `query` or `batch` stops after that part, to see its peak memory.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use nosewise_core::collection::sha256_hex;
use nosewise_core::embed::Embedder;
use nosewise_embed::BgeSmall;

fn report(what: &str, runs: usize, mut f: impl FnMut()) {
    let mut times: Vec<Duration> = (0..runs)
        .map(|_| {
            let start = Instant::now();
            f();
            start.elapsed()
        })
        .collect();
    let first = times[0];
    times.sort();
    let (median, slowest) = (times[runs / 2], times[runs - 1]);
    println!("{what}: first {first:.1?}, median {median:.1?}, slowest {slowest:.1?} ({runs} runs)");
}

fn main() {
    let dir = PathBuf::from(std::env::args_os().nth(1).expect("model folder"));
    let start = Instant::now();
    let model = BgeSmall::load(&dir).unwrap();
    println!("first load in this process: {:.1?}", start.elapsed());

    let query = "how do I make soft edges";
    let documents = |tokens: usize| -> Vec<String> {
        // "boat" is one token; the numbers make the texts differ.
        (0..32)
            .map(|i| format!("{i} {}", "boat ".repeat(tokens - 3)))
            .collect()
    };
    let (short, medium, long) = (documents(32), documents(128), documents(512));
    report("query", 200, || drop(model.embed_query(query).unwrap()));
    let stop_after = std::env::args().nth(2).unwrap_or_default();
    if stop_after == "query" {
        return;
    }
    report("32 documents of 32 tokens", 20, || {
        drop(model.embed_documents(&short).unwrap())
    });
    report("32 documents of 128 tokens", 10, || {
        drop(model.embed_documents(&medium).unwrap())
    });
    report("32 documents of 512 tokens", 5, || {
        drop(model.embed_documents(&long).unwrap())
    });

    if stop_after == "batch" {
        return;
    }
    let path = dir.join("model.safetensors");
    let bytes = std::fs::read(&path).unwrap();
    report("reading the weights", 10, || {
        drop(std::fs::read(&path).unwrap())
    });
    report("hashing the weights", 10, || drop(sha256_hex(&bytes)));
    report("load", 10, || drop(BgeSmall::load(&dir).unwrap()));
}
