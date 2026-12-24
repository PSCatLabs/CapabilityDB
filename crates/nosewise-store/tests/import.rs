//! Importing, updating and removing, in one process.

mod common;

use std::fs;

use common::*;
use nosewise_core::collection::{Edge, Origin, Relation};
use nosewise_core::embed::StubEmbedder;
use nosewise_core::search::{DescribeRequest, QueryError};
use nosewise_store::{Searcher, StoreError, catalog_path, remove};

#[test]
fn unchanged_records_are_not_embedded_again_and_missing_resources_go() {
    let dir = tempfile::tempdir().unwrap();
    let e = TestEmbedder::default();
    let first = documents(
        "k",
        &[
            ("bread", "flour water"),
            ("soup", "leek"),
            ("tea", "leaves"),
        ],
    );
    let mut calls = Vec::new();
    let r = nosewise_store::import(dir.path(), &first, &e, &mut |a, b| calls.push((a, b))).unwrap();
    assert_eq!(
        (r.resources, r.records, r.embedded, r.reused, r.removed),
        (3, 3, 3, 0, 0)
    );
    assert_eq!(calls, [(0, 3), (3, 3)]);
    assert_eq!(files(dir.path()), CLEAN);

    // The same again: nothing to embed.
    let r = nosewise_store::import(dir.path(), &first, &e, &mut |_, _| {}).unwrap();
    assert_eq!((r.embedded, r.reused, r.removed), (0, 3, 0));
    assert_eq!(e.count(), 3);

    // One changed, one gone, one that only has a new title for its resource.
    let mut second = documents("k", &[("bread", "flour water salt"), ("tea", "leaves")]);
    second.resources[1].title = "Green tea".into();
    let r = nosewise_store::import(dir.path(), &second, &e, &mut |_, _| {}).unwrap();
    assert_eq!((r.resources, r.embedded, r.reused, r.removed), (2, 1, 1, 1));
    assert_eq!(e.count(), 4);
    let s = Searcher::open(dir.path()).unwrap();
    assert_eq!(refs(&search(&s, &ask("leek"))).len(), 2);
    assert!(!refs(&search(&s, &ask("soup"))).contains(&"k:soup"));
    assert_eq!(search(&s, &ask("green tea")).hits[0].title, "Green tea");
    let gone = s.describe(&DescribeRequest {
        reference: "k:soup".into(),
    });
    assert!(matches!(gone, Err(QueryError::NotFound(_))));
}

#[test]
fn batches_cover_everything_and_equal_texts_are_embedded_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = documents("k", &[("a", "x")]);
    for i in 0..70 {
        c.records
            .push(record(&format!("n{i}"), "a", &format!("word{i}")));
        c.records.push(record(&format!("s{i}"), "a", "the same"));
    }
    let mut calls = Vec::new();
    let e = StubEmbedder::default();
    let r = nosewise_store::import(dir.path(), &c, &e, &mut |a, b| calls.push((a, b))).unwrap();
    assert_eq!((r.records, r.embedded), (141, 72));
    assert_eq!(calls, [(0, 72), (32, 72), (64, 72), (72, 72)]);
    // Vectors stay with their texts.
    let s = Searcher::open(dir.path()).unwrap();
    let hits = search(&s, &ask("word42")).hits;
    assert_eq!(hits[0].matches[0].snippet, "word42");
}

#[test]
fn other_collections_are_kept_and_import_order_does_not_matter() {
    let (one, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let all = [
        documents("b", &[("x", "apple pie"), ("y", "apple")]),
        documents("a", &[("x", "apple tart"), ("z", "pear")]),
        documents("c", &[("x", "apple cake"), ("y", "apple")]),
    ];
    for c in &all {
        import(one.path(), c).unwrap();
    }
    for c in all.iter().rev() {
        import(two.path(), c).unwrap();
    }
    import(two.path(), &all[0]).unwrap();
    let (s, t) = (
        Searcher::open(one.path()).unwrap(),
        Searcher::open(two.path()).unwrap(),
    );
    let ids: Vec<String> = s.collections().into_iter().map(|c| c.id).collect();
    assert_eq!(ids, ["a", "b", "c"]);
    assert_eq!(s.collections(), t.collections());
    let answer = search(&s, &ask("apple"));
    assert_eq!(answer, search(&t, &ask("apple")));
    assert_eq!(answer.hits[0].matches[0].snippet, "apple");

    remove(one.path(), "b").unwrap();
    let s = Searcher::open(one.path()).unwrap();
    assert_eq!(s.collections().len(), 2);
    assert!(
        refs(&search(&s, &ask("apple")))
            .iter()
            .all(|r| !r.starts_with("b:"))
    );
    let error = remove(one.path(), "b").unwrap_err();
    assert!(error.to_string().contains("a, c"), "{error}");
    // The last one can go too, and the empty catalog still answers.
    remove(one.path(), "a").unwrap();
    remove(one.path(), "c").unwrap();
    let s = Searcher::open(one.path()).unwrap();
    assert!(search(&s, &ask("apple")).hits.is_empty());
    assert_eq!(files(one.path()), CLEAN);
}

#[test]
fn a_failed_import_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    import(dir.path(), &documents("k", &[("bread", "flour water")])).unwrap();
    let before = fs::read(catalog_path(dir.path())).unwrap();

    let texts: Vec<(String, String)> = (0..80)
        .map(|i| (format!("d{i}"), format!("w{i}")))
        .collect();
    let texts: Vec<(&str, &str)> = texts
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    let next = documents("k", &texts);
    // Fails in the second batch, after vectors were written.
    let e = TestEmbedder {
        fail_after: 40,
        ..Default::default()
    };
    let error = nosewise_store::import(dir.path(), &next, &e, &mut |_, _| {}).unwrap_err();
    assert!(matches!(error, StoreError::Embed(_)), "{error}");

    let mut invalid = next.clone();
    invalid.records[0].resource = "nowhere".into();
    assert!(matches!(
        import(dir.path(), &invalid),
        Err(StoreError::Invalid(_))
    ));

    // A model that returns the wrong size.
    let mut e = TestEmbedder::default();
    e.space.dimension = 8;
    assert!(matches!(
        nosewise_store::import(dir.path(), &next, &e, &mut |_, _| {}),
        Err(StoreError::Embed(_))
    ));

    assert_eq!(fs::read(catalog_path(dir.path())).unwrap(), before);
    assert_eq!(files(dir.path()), CLEAN);
    let s = Searcher::open(dir.path()).unwrap();
    assert_eq!(refs(&search(&s, &ask("flour"))), ["k:bread"]);
    // And the lock is free.
    import(dir.path(), &next).unwrap();
}

#[test]
fn another_model_embeds_every_collection_again() {
    let dir = tempfile::tempdir().unwrap();
    import(
        dir.path(),
        &documents("a", &[("x", "apple"), ("y", "pear")]),
    )
    .unwrap();
    let mut e = TestEmbedder::default();
    e.space.revision = "2".into();
    let before = Searcher::open(dir.path()).unwrap();
    let error = before.search(&ask("apple"), &e).unwrap_err();
    assert!(matches!(error, QueryError::SpaceMismatch(_)), "{error}");
    // Words alone need no model.
    let words = nosewise_store::RankOptions {
        meaning: 0.0,
        ..Default::default()
    };
    assert_eq!(
        before
            .search_with(&ask("apple"), &e, &words)
            .unwrap()
            .hits
            .len(),
        1
    );

    let r = nosewise_store::import(
        dir.path(),
        &documents("b", &[("z", "plum")]),
        &e,
        &mut |_, _| {},
    );
    let r = r.unwrap();
    assert_eq!(
        (r.records, r.embedded, r.reused, r.space_changed),
        (1, 3, 0, true)
    );
    let s = Searcher::open(dir.path()).unwrap();
    assert_eq!(refs(&s.search(&ask("apple"), &e).unwrap())[0], "a:x");
    assert!(matches!(
        s.search(&ask("apple"), &StubEmbedder::default()),
        Err(QueryError::SpaceMismatch(_))
    ));
}

#[test]
fn another_query_prefix_embeds_nothing_again() {
    let dir = tempfile::tempdir().unwrap();
    let c = documents("a", &[("x", "apple"), ("y", "pear")]);
    import(dir.path(), &c).unwrap();
    let mut e = TestEmbedder::default();
    e.space.query_prefix = "query: ".into();
    // Searching needs no new import, and importing copies the vectors.
    let s = Searcher::open(dir.path()).unwrap();
    assert_eq!(refs(&s.search(&ask("apple"), &e).unwrap())[0], "a:x");
    let r = nosewise_store::import(dir.path(), &c, &e, &mut |_, _| {}).unwrap();
    assert_eq!((r.embedded, r.reused, r.space_changed), (0, 2, false));
    // A document prefix does change the vectors.
    e.space.document_prefix = "passage: ".into();
    assert!(matches!(
        s.search(&ask("apple"), &e),
        Err(QueryError::SpaceMismatch(_))
    ));
    let r = nosewise_store::import(dir.path(), &c, &e, &mut |_, _| {}).unwrap();
    assert_eq!((r.embedded, r.reused, r.space_changed), (2, 0, true));
}

#[test]
fn unknown_schema_and_damaged_files_are_refused_and_kept() {
    let dir = tempfile::tempdir().unwrap();
    let c = documents("k", &[("bread", "flour")]);
    assert!(matches!(
        Searcher::open(dir.path()),
        Err(QueryError::NoCatalog(_))
    ));
    assert!(matches!(
        remove(dir.path(), "k"),
        Err(StoreError::NoCatalog(_))
    ));
    import(dir.path(), &c).unwrap();
    let path = catalog_path(dir.path());
    let conn = duckdb::Connection::open(&path).unwrap();
    conn.execute_batch("UPDATE meta SET schema_version = 99")
        .unwrap();
    conn.close().unwrap();
    let error = Searcher::open(dir.path()).err().unwrap();
    assert!(matches!(error, QueryError::NoCatalog(_)));
    assert!(error.to_string().contains("schema version 99"), "{error}");
    let error = import(dir.path(), &c).unwrap_err();
    assert!(matches!(error, StoreError::SchemaVersion { found: 99, .. }));
    assert!(error.to_string().contains("import your collections again"));

    fs::write(&path, "not a database").unwrap();
    assert!(matches!(
        Searcher::open(dir.path()),
        Err(QueryError::NoCatalog(_))
    ));
    assert!(matches!(
        import(dir.path(), &c),
        Err(StoreError::Damaged { .. })
    ));
    assert_eq!(fs::read(&path).unwrap(), b"not a database");
}

#[test]
fn leftovers_are_removed_only_if_they_are_ours() {
    let dir = tempfile::tempdir().unwrap();
    let make = |name: &str, files: &[&str]| {
        let folder = dir.path().join(name);
        fs::create_dir_all(&folder).unwrap();
        for f in files {
            fs::write(folder.join(f), "x").unwrap();
        }
        folder
    };
    let dead = make(
        ".nosewise-build-dead",
        &["catalog.duckdb", "catalog.duckdb.wal"],
    );
    let mixed = make(".nosewise-build-mixed", &["catalog.duckdb", "notes.txt"]);
    let other = make("mine", &["catalog.duckdb"]);
    let file = dir.path().join(".nosewise-build-file");
    fs::write(&file, "x").unwrap();
    import(dir.path(), &documents("k", &[("bread", "flour")])).unwrap();
    assert!(!dead.exists());
    assert!(mixed.join("notes.txt").exists());
    assert!(other.join("catalog.duckdb").exists());
    assert!(file.exists());
}

#[test]
fn odd_paths_and_texts_survive() {
    let dir = tempfile::tempdir().unwrap();
    let odd = dir.path().join("it's; DROP TABLE x --").join("日本");
    let mut c = documents("k", &[("a", "semi; quote ' \" back \\ 🙂")]);
    c.edges.push(Edge {
        from: "a".into(),
        to: "far:away".into(),
        relation: Relation::DependsOn,
        origin: Origin::Declared,
        evidence: "'); --".into(),
    });
    import(&odd, &c).unwrap();
    import(&odd, &c).unwrap();
    let s = Searcher::open(&odd).unwrap();
    assert!(
        search(&s, &ask("quote")).hits[0].matches[0]
            .snippet
            .contains("\\ 🙂")
    );
    let d = s
        .describe(&DescribeRequest {
            reference: "k:a".into(),
        })
        .unwrap();
    assert_eq!(d.edges[0].evidence, "'); --");
    assert_eq!(d.edges[0].to, "far:away");
}
