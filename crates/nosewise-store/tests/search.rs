//! Search, describe and content, in one process.

mod common;

use std::collections::BTreeMap;

use common::*;
use nosewise_core::collection::{
    Collection, Content, ContentRef, Edge, Origin, Relation, Requirement,
};
use nosewise_core::embed::StubEmbedder;
use nosewise_core::search::{
    Compatibility, ContentRequest, DescribeRequest, Hit, QueryError, SearchRequest, Via,
    compatibility,
};
use nosewise_store::{RankOptions, Searcher, catalog_path};

fn opened(collections: &[Collection]) -> (tempfile::TempDir, Searcher) {
    let dir = tempfile::tempdir().unwrap();
    for c in collections {
        import(dir.path(), c).unwrap();
    }
    let s = Searcher::open(dir.path()).unwrap();
    (dir, s)
}

fn failure(s: &Searcher, r: SearchRequest) -> QueryError {
    s.search(&r, &StubEmbedder::default()).unwrap_err()
}

#[test]
fn a_searcher_can_be_shared_between_threads() {
    fn check<T: Send + Sync>() {}
    check::<Searcher>();
}

#[test]
fn results_are_grouped_and_a_large_resource_cannot_crowd_out_others() {
    let mut c = documents(
        "k",
        &[
            ("big", "paint"),
            ("small", "how to paint a wall with a roller"),
        ],
    );
    for i in 0..400 {
        c.records.push(record(
            &format!("big{i}"),
            "big",
            &format!("paint wall {i}"),
        ));
    }
    let (_dir, s) = opened(&[c]);
    let r = search(&s, &ask("paint wall"));
    assert_eq!(refs(&r), ["k:big", "k:small"]);
    assert_eq!(r.hits[0].matches.len(), 3);
    for via in [Via::Meaning, Via::Words] {
        assert!(r.hits[0].matches.iter().any(|m| m.via.contains(&via)));
    }
    assert!(!r.truncated);
}

#[test]
fn exact_names_come_first() {
    let mut c = documents(
        "k",
        &[
            ("wash", "a thin layer"),
            ("talk", "pkwash pkwash pkwash wash wash, all about it"),
            ("lib", "nothing alike"),
        ],
    );
    c.records.push(record("lib#2", "lib", "a procedure"));
    c.records[3].names = vec!["pkWash".into(), "set color".into()];
    c.resources.push(resource("Empty", "document"));
    let (_dir, s) = opened(&[c]);
    let top = |q: &str| search(&s, &ask(q)).hits.remove(0);
    // A record name, in any case, with the record that has it first.
    let hit = top(" PKWASH ");
    assert_eq!(hit.reference, "k:lib");
    assert_eq!(hit.matches[0].snippet, "a procedure");
    assert_eq!(hit.matches[0].via[0], Via::Name);
    assert!(!hit.matches[1].via.contains(&Via::Name));
    assert_eq!(top("set color").reference, "k:lib");
    // Resource id, full ref and title.
    for q in ["wash", "K:Wash", "title of WASH"] {
        let hit = top(q);
        assert_eq!(hit.reference, "k:wash", "{q}");
        assert_eq!(hit.matches[0].via[0], Via::Name);
    }
    // A resource with no records can still be found by name.
    let hit = top("empty");
    assert_eq!((hit.reference.as_str(), hit.matches.len()), ("k:Empty", 0));
    // Filters hold for names too.
    let r = SearchRequest {
        kinds: vec!["skill".into()],
        ..ask("wash")
    };
    assert!(search(&s, &r).hits.is_empty());
}

#[test]
fn filters_apply_before_the_best_are_taken() {
    // 300 better matches that the filters exclude, and one poor one that fits.
    let mut c = collection("k");
    for i in 0..300 {
        let id = format!("d{i}");
        c.resources.push(resource(&id, "document"));
        c.records
            .push(record(&format!("{id}#1"), &id, "glaze glaze"));
    }
    let mut fits = resource("fits", "skill");
    fits.tags = vec!["clay".into(), "kiln".into()];
    c.resources.push(fits);
    c.records.push(record(
        "fits#1",
        "fits",
        "one glaze among a great many other words",
    ));
    let mut other = documents("other", &[("o", "glaze")]);
    other.resources[0].tags = vec!["wood".into()];
    let (_dir, s) = opened(&[c, other]);
    let filter = |r: SearchRequest| {
        refs(&search(&s, &r))
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        filter(SearchRequest {
            kinds: vec!["skill".into()],
            ..ask("glaze")
        }),
        ["k:fits"]
    );
    let tags = |t: &[&str]| t.iter().map(|t| t.to_string()).collect::<Vec<_>>();
    assert_eq!(
        filter(SearchRequest {
            tags: tags(&["clay", "kiln"]),
            ..ask("glaze")
        }),
        ["k:fits"]
    );
    assert!(
        filter(SearchRequest {
            tags: tags(&["clay", "wood"]),
            ..ask("glaze")
        })
        .is_empty()
    );
    let other = |t: &[&str]| SearchRequest {
        collections: vec!["other".into()],
        tags: tags(t),
        ..ask("glaze")
    };
    assert_eq!(filter(other(&[])), ["other:o"]);

    // A tag nobody has is a wrong guess, not a search without results.
    let clay = failure(&s, other(&["wood", "clay"])).to_string();
    assert!(
        clay.ends_with("no tag \"clay\"; use some of: wood"),
        "{clay}"
    );
    let (_dir, s) = opened(&[documents("k", &[("a", "glaze")])]);
    let none = failure(
        &s,
        SearchRequest {
            tags: tags(&["x"]),
            ..ask("glaze")
        },
    );
    assert!(
        matches!(&none, QueryError::NotFound(m) if m.contains("has tags")),
        "{none}"
    );
}

#[test]
fn incompatible_resources_are_left_out_and_counted() {
    let mut c = collection("k");
    for i in 0..500 {
        let mut r = resource(&format!("new{i}"), "skill");
        r.requires = vec![Requirement {
            runtime: "node".into(),
            version: ">=22".into(),
        }];
        c.records
            .push(record(&format!("{}#1", r.id), &r.id, "glaze"));
        c.resources.push(r);
    }
    for (id, version) in [("old", ">=18"), ("poor", ">=18")] {
        let mut r = resource(id, "skill");
        r.requires = vec![Requirement {
            runtime: "node".into(),
            version: version.into(),
        }];
        c.resources.push(r);
    }
    c.records
        .push(record("old#1", "old", "glaze and more words"));
    c.records
        .push(record("poor#1", "poor", "nothing in common at all here"));
    c.resources.push(resource("plain", "document"));
    c.records.push(record("plain#1", "plain", "unrelated"));
    let (_dir, s) = opened(&[c]);
    let r = SearchRequest {
        runtimes: BTreeMap::from([("node".into(), "20.1.0".into())]),
        ..ask("glaze")
    };
    let answer = search(&s, &r);
    assert_eq!(refs(&answer)[0], "k:old");
    assert_eq!(answer.hits.len(), 3);
    assert_eq!(answer.hits[0].compatibility, Compatibility::Compatible);
    let plain = answer
        .hits
        .iter()
        .find(|h| h.reference == "k:plain")
        .unwrap();
    assert_eq!(plain.compatibility, Compatibility::Unstated);
    // At most a full list of candidates can match.
    assert_eq!(answer.incompatible, 400);
    // Without runtimes nothing is left out, and unknown is said.
    let answer = search(&s, &ask("new7"));
    assert_eq!(
        (answer.hits[0].reference.as_str(), answer.incompatible),
        ("k:new7", 0)
    );
    assert!(matches!(
        answer.hits[0].compatibility,
        Compatibility::Unknown { .. }
    ));
}

#[test]
fn only_incompatible_resources_ranked_above_the_answer_count() {
    let mut c = documents(
        "k",
        &[
            ("best", "glaze"),
            ("good", "glaze two"),
            ("weak", "glaze and a great many other words that dilute it"),
        ],
    );
    for i in [0, 2] {
        c.resources[i].requires = vec![Requirement {
            runtime: "node".into(),
            version: ">=22".into(),
        }];
    }
    let (_dir, s) = opened(&[c]);
    let count = |limit| {
        let r = search(
            &s,
            &SearchRequest {
                runtimes: BTreeMap::from([("node".into(), "20.0.0".into())]),
                limit: Some(limit),
                ..ask("glaze")
            },
        );
        assert_eq!(refs(&r), ["k:good"]);
        r.incompatible
    };
    // The answer is full, and only `best` would have come before it.
    assert_eq!(count(1), 1);
    // There was room for `weak` too.
    assert_eq!(count(2), 2);
}

/// The rule is `compatibility` in the core; the store must not add its own.
#[test]
fn a_pre_release_runtime_is_accepted_and_judged_by_the_core() {
    let mut c = documents(
        "k",
        &[("old", "glaze"), ("same", "glaze"), ("new", "glaze")],
    );
    for (r, version) in c.resources.iter_mut().zip([">=0.7.1", ">=0.9.0", ">=1"]) {
        r.requires = vec![Requirement {
            runtime: "tool".into(),
            version: version.into(),
        }];
    }
    let requires: Vec<_> = c.resources.iter().map(|r| r.requires.clone()).collect();
    let (_dir, s) = opened(&[c]);
    let runtimes = BTreeMap::from([("tool".to_owned(), "0.9.0-rc.1".to_owned())]);
    let r = SearchRequest {
        runtimes: runtimes.clone(),
        ..ask("glaze")
    };
    let answer = search(&s, &r);
    assert_eq!(refs(&answer), ["k:old", "k:same"]);
    assert_eq!(answer.hits[0].compatibility, Compatibility::Compatible);
    for (hit, requires) in answer.hits.iter().zip(&requires) {
        assert_eq!(hit.compatibility, compatibility(requires, &runtimes));
    }
    assert_eq!(answer.incompatible, 1);
}

#[test]
fn a_searcher_survives_a_missing_or_damaged_catalog() {
    let (dir, mut s) = opened(&[documents("k", &[("a", "apple")])]);
    let path = catalog_path(dir.path());
    std::fs::remove_file(&path).unwrap();
    assert!(matches!(s.refresh(), Err(QueryError::NoCatalog(_))));
    std::fs::write(&path, "not a database").unwrap();
    assert!(matches!(s.refresh(), Err(QueryError::NoCatalog(_))));
    assert_eq!(refs(&search(&s, &ask("apple"))), ["k:a"]);
    std::fs::remove_file(&path).unwrap();
    import(dir.path(), &documents("k", &[("b", "apple")])).unwrap();
    assert!(s.refresh().unwrap());
    assert_eq!(refs(&search(&s, &ask("apple"))), ["k:b"]);
}

#[test]
fn limits_and_the_token_budget_hold() {
    let texts: Vec<(String, String)> = (0..30)
        .map(|i| {
            (
                format!("d{i}"),
                format!("glaze number {i} {}", "more ".repeat(90)),
            )
        })
        .collect();
    let texts: Vec<(&str, &str)> = texts
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    let mut c = documents("k", &texts);
    c.resources[0].summary = "long ".repeat(10_000);
    let (_dir, s) = opened(&[c]);
    let get = |limit, token_budget| {
        search(
            &s,
            &SearchRequest {
                limit,
                token_budget,
                ..ask("glaze")
            },
        )
    };
    assert_eq!(get(None, None).hits.len(), 5);
    assert_eq!(get(Some(20), None).hits.len(), 20);
    assert!(get(Some(20), None).truncated);
    let mut sizes = Vec::new();
    for budget in [0, 1, 300, 600, 1_200] {
        let r = get(Some(20), Some(budget));
        assert!(r.truncated && !r.hits.is_empty());
        let bytes = serde_json::to_vec(&r).unwrap().len();
        assert!(
            r.hits.len() == 1 || bytes <= budget * 4,
            "{bytes} for {budget}"
        );
        sizes.push(r.hits.len());
    }
    assert!(sizes[0] == 1 && sizes[4] > 2, "{sizes:?}");
    let whole = get(Some(20), Some(1_000_000));
    assert_eq!(whole.hits.len(), 20);
    for h in &whole.hits {
        assert!(h.summary.chars().count() <= 1_000);
        assert!(h.matches[0].snippet.chars().count() <= 240);
        assert!(h.matches[0].snippet.contains("glaze"));
    }
}

#[test]
fn bad_requests_say_what_to_do() {
    let (_dir, s) = opened(&[documents("k", &[("a", "x")])]);
    let long = "x".repeat(1_001);
    for (r, says) in [
        (ask(" \n"), "empty"),
        (ask(&long), "1000"),
        (
            SearchRequest {
                limit: Some(0),
                ..ask("x")
            },
            "1 to 20",
        ),
        (
            SearchRequest {
                limit: Some(21),
                ..ask("x")
            },
            "1 to 20",
        ),
        (
            SearchRequest {
                runtimes: BTreeMap::from([("node".into(), "22".into())]),
                ..ask("x")
            },
            "three numbers",
        ),
    ] {
        let e = failure(&s, r);
        assert!(matches!(e, QueryError::InvalidRequest(_)), "{e}");
        assert!(e.to_string().contains(says), "{e}");
    }
    let e = failure(
        &s,
        SearchRequest {
            collections: vec!["nope".into()],
            ..ask("x")
        },
    );
    assert!(
        matches!(e, QueryError::NotFound(_)) && e.to_string().contains("use one of: k"),
        "{e}"
    );
    assert_eq!(search(&s, &ask(&"é".repeat(1_000))).hits.len(), 1);
    for options in [
        RankOptions {
            meaning: f64::NAN,
            ..Default::default()
        },
        RankOptions {
            words: -1.0,
            ..Default::default()
        },
        RankOptions {
            meaning: 0.0,
            words: 0.0,
            names: false,
        },
    ] {
        let e = s.search_with(&ask("x"), &StubEmbedder::default(), &options);
        assert!(matches!(e, Err(QueryError::InvalidRequest(_))));
    }
}

#[test]
fn each_way_to_search_can_run_alone() {
    let (_dir, s) = opened(&[documents(
        "k",
        &[("a", "apple"), ("b", "pear"), ("apple", "plum")],
    )]);
    let run = |meaning, words, names| {
        let options = RankOptions {
            meaning,
            words,
            names,
        };
        s.search_with(&ask("apple"), &StubEmbedder::default(), &options)
            .unwrap()
    };
    let r = run(1.0, 0.0, false);
    assert_eq!(refs(&r)[0], "k:a");
    assert!(r.hits.iter().all(|h| h.matches[0].via == [Via::Meaning]));
    let r = run(0.0, 1.0, false);
    assert_eq!(refs(&r), ["k:a"]);
    assert_eq!(r.hits[0].matches[0].via, [Via::Words]);
    let r = run(0.0, 0.0, true);
    assert_eq!(refs(&r), ["k:apple"]);
    assert_eq!(r.hits[0].matches[0].via, [Via::Name]);
    assert_eq!(run(1.0, 1.0, true), search(&s, &ask("apple")));
}

fn edge(from: &str, to: &str) -> Edge {
    Edge {
        from: from.into(),
        to: to.into(),
        relation: Relation::DependsOn,
        origin: Origin::Declared,
        evidence: "manifest".into(),
    }
}

#[test]
fn describe_shows_files_and_edges_both_ways() {
    let mut a = documents("a", &[("x", "one"), ("y", "two")]);
    a.resources[0].usage = vec!["Load it".into()];
    a.resources[0].ext.insert("own".into(), 1.into());
    a.contents.push(Content::from_text(
        "x",
        "b.md",
        "text/markdown",
        "text".into(),
    ));
    a.contents.push(Content {
        text: None,
        url: Some("https://example.invalid/a.png".into()),
        ..Content::from_text("x", "a.png", "image/png", "pixels".into())
    });
    a.edges = vec![edge("x", "y"), edge("y", "a:x")];
    let mut b = documents("b", &[("x", "three")]);
    b.edges = vec![edge("x", "a:x")];
    let (_dir, s) = opened(&[a.clone(), b]);
    let d = s
        .describe(&DescribeRequest {
            reference: "a:x".into(),
        })
        .unwrap();
    assert_eq!(d.resource, a.resources[0]);
    let ends: Vec<_> = d
        .edges
        .iter()
        .map(|e| (e.from.as_str(), e.to.as_str()))
        .collect();
    assert_eq!(ends, [("a:x", "a:y"), ("a:y", "a:x"), ("b:x", "a:x")]);
    let listed: Vec<_> = d
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.url.is_some()))
        .collect();
    assert_eq!(listed, [("a.png", true), ("b.md", false)]);
    assert!(!d.truncated);
    let e = s
        .describe(&DescribeRequest {
            reference: "x".into(),
        })
        .unwrap_err();
    assert!(matches!(e, QueryError::InvalidRequest(_)));

    let info = &s.collections()[0];
    assert_eq!(
        (info.records, &info.kinds),
        (2, &BTreeMap::from([("document".to_owned(), 2)]))
    );
}

#[test]
fn describe_says_when_it_was_cut() {
    let mut c = documents("k", &[("x", "one")]);
    for i in 0..201 {
        c.contents.push(Content::from_text(
            "x",
            &format!("{i:03}"),
            "text/plain",
            String::new(),
        ));
    }
    let (_dir, s) = opened(&[c]);
    let d = s
        .describe(&DescribeRequest {
            reference: "k:x".into(),
        })
        .unwrap();
    assert_eq!((d.files.len(), d.truncated), (200, true));
}

#[test]
fn content_is_paged_and_says_when_it_is_elsewhere() {
    let mut c = documents("k", &[("x", "one")]);
    let text = "first\nsecond é\nthird\n";
    c.contents
        .push(Content::from_text("x", "a.txt", "text/plain", text.into()));
    c.contents.push(Content::from_text(
        "x",
        "empty",
        "text/plain",
        String::new(),
    ));
    c.contents.push(Content {
        text: None,
        url: Some("https://example.invalid/a.png".into()),
        ..Content::from_text("x", "a.png", "image/png", "pixels".into())
    });
    c.records[0].content = Some(ContentRef {
        path: "a.txt".into(),
        lines: Some((2, 2)),
    });
    let (_dir, s) = opened(&[c]);
    let get = |path: &str, lines, max_chars| {
        s.content(&ContentRequest {
            reference: "k:x".into(),
            path: path.into(),
            lines,
            max_chars,
        })
    };
    let whole = get("a.txt", None, None).unwrap();
    assert_eq!(
        (whole.text.as_str(), whole.total_lines, whole.next_line),
        (text, 3, None)
    );
    let at = search(&s, &ask("one")).hits[0].matches[0]
        .content
        .clone()
        .unwrap();
    assert_eq!(get(&at.path, at.lines, None).unwrap().text, "second é\n");
    let part = get("a.txt", None, Some(14)).unwrap();
    assert_eq!(
        (part.lines, part.next_line, part.line_cut),
        ((1, 1), Some(2), false)
    );
    assert_eq!(part.sha256, whole.sha256);
    let cut = get("a.txt", Some((2, 3)), Some(8)).unwrap();
    assert_eq!(
        (cut.text.as_str(), cut.next_line, cut.line_cut),
        ("second é", Some(3), true)
    );
    assert_eq!(get("empty", None, None).unwrap().text, "");

    let e = get("a.png", None, None).unwrap_err();
    assert!(matches!(&e, QueryError::NotStored(m) if m.contains("https://example.invalid/a.png")));
    assert!(matches!(
        get("b.txt", None, None),
        Err(QueryError::NotFound(_))
    ));
    for (lines, max) in [
        (Some((0, 1)), None),
        (Some((3, 2)), None),
        (Some((4, 5)), None),
        (None, Some(0)),
        (None, Some(60_001)),
    ] {
        let e = get("a.txt", lines, max).unwrap_err();
        assert!(matches!(e, QueryError::InvalidRequest(_)), "{e}");
    }
}

#[test]
fn other_wordings_help_and_are_not_names() {
    let (_dir, s) = opened(&[documents(
        "k",
        &[
            ("stipple", "shading made of dots"),
            ("salt", "specks of salt on wet paint"),
            ("flour", "specks of flour"),
        ],
    )]);
    let ask = |rephrased: &[&str]| SearchRequest {
        rephrased: rephrased.iter().map(|s| s.to_string()).collect(),
        ..ask("specks")
    };
    let place = |rephrased: &[&str]| {
        let r = search(&s, &ask(rephrased));
        refs(&r).iter().position(|r| *r == "k:stipple").unwrap()
    };
    let (two, three) = (
        ["dots shading", "shading with dots"],
        ["dots", "shading", "dots shading"],
    );
    assert_eq!(place(&[]), 2);
    // Two guesses count as much as the request itself, and do not outvote it.
    assert_eq!(place(&two), 1);
    assert_eq!(place(&three), 0);
    // An exact name counts only in `query`, where nobody guessed it.
    let r = search(&s, &ask(&["stipple"]));
    let named = |h: &Hit| h.matches.iter().any(|m| m.via.contains(&Via::Name));
    assert!(!r.hits.iter().any(named));

    for bad in [
        &["a", "b", "c", "d"][..],
        &[" "],
        &["x".repeat(1_001).as_str()],
    ] {
        let e = failure(&s, ask(bad));
        assert!(matches!(e, QueryError::InvalidRequest(_)), "{bad:?}");
    }
}
