#![allow(dead_code)]

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use nosewise_core::collection::{Collection, FORMAT, Header, Record, Resource};
use nosewise_core::embed::{EmbedError, Embedder, Space, StubEmbedder};
use nosewise_core::search::{SearchRequest, SearchResponse};
use nosewise_store::{ImportReport, Searcher, StoreError};

pub fn collection(id: &str) -> Collection {
    Collection {
        header: Header {
            format: FORMAT.into(),
            id: id.into(),
            title: format!("The {id}"),
            ..Default::default()
        },
        ..Default::default()
    }
}

pub fn resource(id: &str, kind: &str) -> Resource {
    Resource {
        id: id.into(),
        kind: kind.into(),
        title: format!("Title of {id}"),
        summary: format!("Summary of {id}"),
        ..Default::default()
    }
}

pub fn record(id: &str, resource: &str, text: &str) -> Record {
    Record {
        id: id.into(),
        resource: resource.into(),
        role: "section".into(),
        title: "Section".into(),
        text: text.into(),
        ..Default::default()
    }
}

/// A collection of documents with one record each.
pub fn documents(id: &str, texts: &[(&str, &str)]) -> Collection {
    let mut c = collection(id);
    for (name, text) in texts {
        c.resources.push(resource(name, "document"));
        c.records.push(record(&format!("{name}#1"), name, text));
    }
    c
}

/// The stub, counting texts and able to fail or to be another space.
pub struct TestEmbedder {
    pub stub: StubEmbedder,
    pub space: Space,
    pub embedded: AtomicUsize,
    pub fail_after: usize,
}

impl Default for TestEmbedder {
    fn default() -> Self {
        let stub = StubEmbedder::default();
        TestEmbedder {
            space: stub.space().clone(),
            stub,
            embedded: AtomicUsize::new(0),
            fail_after: usize::MAX,
        }
    }
}

impl TestEmbedder {
    pub fn count(&self) -> usize {
        self.embedded.load(Ordering::SeqCst)
    }
}

impl Embedder for TestEmbedder {
    fn space(&self) -> &Space {
        &self.space
    }
    fn embed_documents(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
        if self.embedded.fetch_add(texts.len(), Ordering::SeqCst) + texts.len() > self.fail_after {
            return Err(EmbedError("told to fail".into()));
        }
        self.stub.embed_documents(texts)
    }
    fn embed_query(&self, text: &str) -> Result<Vec<f32>, EmbedError> {
        self.stub.embed_query(text)
    }
}

pub fn import(dir: &Path, c: &Collection) -> Result<ImportReport, StoreError> {
    nosewise_store::import(dir, c, &StubEmbedder::default(), &mut |_, _| {})
}

pub fn ask(query: &str) -> SearchRequest {
    SearchRequest {
        query: query.into(),
        ..Default::default()
    }
}

pub fn search(s: &Searcher, r: &SearchRequest) -> SearchResponse {
    s.search(r, &StubEmbedder::default()).unwrap()
}

pub fn refs(r: &SearchResponse) -> Vec<&str> {
    r.hits.iter().map(|h| h.reference.as_str()).collect()
}

/// Names in the catalog folder, sorted.
pub fn files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

pub const CLEAN: [&str; 2] = ["catalog.duckdb", "catalog.lock"];
