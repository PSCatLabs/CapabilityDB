//! Runs the labelled queries against a catalog in several ranking modes.

mod metrics;

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use clap::Parser;
use metrics::{Query, Score};
use nosewise_core::collection::Collection;
use nosewise_core::embed::{EmbedError, Embedder, Space};
use nosewise_core::search::{DescribeRequest, SearchRequest, SearchResponse};
use nosewise_embed::BgeSmall;
use nosewise_store::{RankOptions, Searcher};

/// Measures search quality. See eval/README.md for the metrics.
#[derive(Parser)]
struct Args {
    /// Folder for the catalog.
    #[arg(long)]
    catalog: PathBuf,
    /// Folder of the bge-small model.
    #[arg(long, env = "NOSEWISE_MODEL_DIR")]
    model: PathBuf,
    /// Collection files to import first.
    #[arg(long)]
    import: Vec<PathBuf>,
    /// Query files.
    #[arg(required = true)]
    queries: Vec<PathBuf>,
    /// `tune` while choosing options, `test` once at the end.
    #[arg(long)]
    split: String,
    /// Weight of words, with meaning at 1. Repeat to compare.
    #[arg(long)]
    words: Vec<f64>,
    /// Search all collections together, not only the one of the query file.
    #[arg(long)]
    mixed: bool,
    /// JSON files with other wordings of each query, `{"id": ["...", "..."]}`.
    #[arg(long)]
    rephrased: Vec<PathBuf>,
    /// Only the mode with this name.
    #[arg(long)]
    only: Option<String>,
    /// List the results of queries that are not perfect, and all without an answer.
    #[arg(long)]
    show: bool,
}

/// Remembers query vectors, so that modes differ only in ranking.
struct Cached<'a> {
    model: &'a BgeSmall,
    seen: Mutex<HashMap<String, Vec<f32>>>,
}

impl Embedder for Cached<'_> {
    fn space(&self) -> &Space {
        self.model.space()
    }
    fn embed_documents(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
        self.model.embed_documents(texts)
    }
    fn embed_query(&self, text: &str) -> Result<Vec<f32>, EmbedError> {
        let mut seen = self.seen.lock().expect("one thread");
        if let Some(v) = seen.get(text) {
            return Ok(v.clone());
        }
        let v = self.model.embed_query(text)?;
        seen.insert(text.to_owned(), v.clone());
        Ok(v)
    }
}

struct Mode {
    name: String,
    options: RankOptions,
    prefix: bool,
}

fn modes(words: &[f64]) -> Vec<Mode> {
    let mode = |name: String, prefix, meaning, words, names| Mode {
        name,
        prefix,
        options: RankOptions {
            meaning,
            words,
            names,
        },
    };
    let mut out = vec![mode("words".into(), true, 0.0, 1.0, false)];
    for prefix in [true, false] {
        let tag = if prefix { "" } else { "-noprefix" };
        out.push(mode(format!("meaning{tag}"), prefix, 1.0, 0.0, false));
        for &w in words {
            out.push(mode(format!("hybrid{w}{tag}"), prefix, 1.0, w, true));
        }
    }
    out
}

#[derive(Default)]
struct Sum {
    n: usize,
    recall: f64,
    mrr: f64,
    ndcg: f64,
    evidence: (usize, f64),
}

impl Sum {
    fn add(&mut self, s: Score) {
        self.n += 1;
        self.recall += s.recall5;
        self.mrr += s.mrr10;
        self.ndcg += s.ndcg10;
        if let Some(e) = s.evidence5 {
            self.evidence.0 += 1;
            self.evidence.1 += e;
        }
    }
    fn print(&self, name: &str) {
        let n = self.n.max(1) as f64;
        println!(
            "  {name:<20} {:>3}  {:.3}  {:.3}  {:.3}  {:.3} ({})",
            self.n,
            self.recall / n,
            self.mrr / n,
            self.ndcg / n,
            self.evidence.1 / self.evidence.0.max(1) as f64,
            self.evidence.0,
        );
    }
}

fn main() -> Result<()> {
    let args = Args::parse();
    if !matches!(args.split.as_str(), "tune" | "test") {
        bail!("--split is tune or test");
    }
    let weights = if args.words.is_empty() {
        vec![RankOptions::default().words]
    } else {
        args.words.clone()
    };

    let with = BgeSmall::load(&args.model)?;
    for file in &args.import {
        let input = std::io::BufReader::new(std::fs::File::open(file)?);
        let collection = Collection::read(input).with_context(|| file.display().to_string())?;
        let start = Instant::now();
        let report = nosewise_store::import(&args.catalog, &collection, &with, &mut |_, _| {})?;
        println!(
            "import {}: {} resources, {} records, {} embedded, {} reused, {:.1} s",
            report.collection,
            report.resources,
            report.records,
            report.embedded,
            report.reused,
            start.elapsed().as_secs_f64()
        );
    }
    let without = BgeSmall::load(&args.model)?.with_query_prefix(false);
    let cached = [&without, &with].map(|model| Cached {
        model,
        seen: Mutex::default(),
    });
    let searcher = Searcher::open(&args.catalog)?;
    let mut rephrased: HashMap<String, Vec<String>> = HashMap::new();
    for file in &args.rephrased {
        let more: HashMap<_, _> = serde_json::from_slice(&std::fs::read(file)?)?;
        rephrased.extend(more);
    }

    for file in &args.queries {
        let stem = file.file_stem().context("no name")?.to_string_lossy();
        // `pscat-2.jsonl` has more queries for the collection `pscat`.
        let collection = match stem.rsplit_once('-') {
            Some((name, n)) if n.bytes().all(|b| b.is_ascii_digit()) => name,
            _ => &*stem,
        };
        let queries: Vec<Query> = std::fs::read_to_string(file)?
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(serde_json::from_str)
            .collect::<Result<_, _>>()
            .with_context(|| file.display().to_string())?;
        for reference in queries.iter().flat_map(|q| &q.relevant) {
            let request = DescribeRequest {
                reference: reference.reference.clone(),
            };
            if searcher.describe(&request).is_err() {
                println!("MISSING from the catalog: {}", reference.reference);
            }
        }
        let queries: Vec<_> = queries
            .into_iter()
            .filter(|q| q.split == args.split)
            .collect();
        println!(
            "\n{collection}, {} split, {} queries{}\n  {:<20} {:>3}  R@5    MRR    nDCG   evidence",
            args.split,
            queries.len(),
            if args.mixed {
                ", all collections searched"
            } else {
                ""
            },
            "mode",
            "n"
        );
        let mut baseline: Option<Vec<Option<Score>>> = None;
        for mode in modes(&weights) {
            if args.only.as_ref().is_some_and(|o| *o != mode.name) {
                continue;
            }
            let slowest = Cell::new(Duration::ZERO);
            let run = |q: &Query| -> Result<SearchResponse> {
                let request = SearchRequest {
                    query: q.query.clone(),
                    rephrased: rephrased.get(&q.id).cloned().unwrap_or_default(),
                    collections: if q.collections.is_empty() && !args.mixed {
                        vec![collection.to_string()]
                    } else {
                        q.collections.clone()
                    },
                    kinds: q.kinds.clone(),
                    tags: q.tags.clone(),
                    runtimes: q.runtimes.clone(),
                    limit: Some(10),
                    token_budget: None,
                };
                let embedder = &cached[usize::from(mode.prefix)];
                let start = Instant::now();
                let response = searcher.search_with(&request, embedder, &mode.options)?;
                slowest.set(slowest.get().max(start.elapsed()));
                Ok(response)
            };
            let responses = queries.iter().map(run).collect::<Result<Vec<_>>>()?;
            let scores: Vec<_> = queries
                .iter()
                .zip(&responses)
                .map(|(q, r)| q.score(r))
                .collect();
            let mut all = Sum::default();
            let mut by_category: BTreeMap<&str, Sum> = BTreeMap::new();
            for (q, s) in queries.iter().zip(&scores) {
                if let Some(s) = s {
                    all.add(*s);
                    by_category.entry(&q.category).or_default().add(*s);
                }
            }
            all.print(&mode.name);
            let versions: Vec<_> = queries
                .iter()
                .zip(&responses)
                .filter(|(q, _)| q.category == "version" && q.relevant.is_empty())
                .map(|(q, r)| (&q.id, q.version_pass(r)))
                .collect();
            let failed: Vec<_> = versions.iter().filter(|v| !v.1).map(|v| v.0).collect();
            let mut notes = vec![format!(
                "version limits {}/{}{}",
                versions.len() - failed.len(),
                versions.len(),
                if failed.is_empty() {
                    String::new()
                } else {
                    format!(", failed {failed:?}")
                }
            )];
            if let Some(base) = &baseline {
                let pairs = || scores.iter().zip(base).filter_map(|(a, b)| a.zip(*b));
                let won = pairs().filter(|(a, b)| a.ndcg10 > b.ndcg10 + 1e-9).count();
                let lost = pairs().filter(|(a, b)| a.ndcg10 < b.ndcg10 - 1e-9).count();
                notes.push(format!("nDCG against meaning: {won} won, {lost} lost"));
            }
            println!("       {}", notes.join("; "));
            if mode.name == "meaning" {
                baseline = Some(scores.clone());
            }
            if args.show {
                for (category, sum) in &by_category {
                    sum.print(&format!("  {category}"));
                }
                println!(
                    "       slowest search {:.1} ms",
                    slowest.get().as_secs_f64() * 1e3
                );
                for ((q, r), s) in queries.iter().zip(&responses).zip(&scores) {
                    let score = s.map_or("-".into(), |s| format!("{:.3}", s.ndcg10));
                    println!("    {} nDCG {score}  {}", q.id, q.query);
                    if s.is_some_and(|s| s.mrr10 == 1.0 && s.recall5 == 1.0) {
                        continue;
                    }
                    let grade = |reference: &str| {
                        q.relevant
                            .iter()
                            .find(|l| l.reference == reference)
                            .map_or(0, |l| l.grade)
                    };
                    for h in r.hits.iter().take(5) {
                        let evidence = h.matches.first().map_or("", |m| m.title.as_str());
                        println!(
                            "      {} {}  [{evidence}]",
                            grade(&h.reference),
                            h.reference
                        );
                    }
                    let shown: Vec<_> = r.hits.iter().take(5).map(|h| &h.reference).collect();
                    let missed: Vec<_> = q
                        .relevant
                        .iter()
                        .filter(|l| l.grade == 3 && !shown.contains(&&l.reference))
                        .map(|l| &l.reference)
                        .collect();
                    if !missed.is_empty() {
                        println!("      missed {missed:?}");
                    }
                }
            }
        }
    }
    Ok(())
}
