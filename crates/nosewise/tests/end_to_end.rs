//! From source files to answers, with the real programs and the real model.
//!
//! `cargo test --release --workspace` builds the importer beside `nosewise`; then
//! `NOSEWISE_MODEL_DIR=... cargo test --release --workspace --test end_to_end -- --ignored`.

mod common;

use std::path::Path;
use std::process::Command;

use common::*;
use nosewise_core::search::SearchResponse;
use rmcp::ServiceExt;
use rmcp::model::CallToolRequestParams;
use rmcp::transport::TokioChildProcess;
use serde_json::{Value, json};

/// The importer is only ever run as a program: this crate does not know it.
fn collect(kind: &str, fixture: &str, id: &str, file: &Path) {
    let importer = Path::new(env!("CARGO_BIN_EXE_nosewise"))
        .with_file_name(format!("nosewise-import{}", std::env::consts::EXE_SUFFIX));
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(fixture);
    let status = Command::new(importer)
        .arg(kind)
        .arg(source)
        .args(["--id", id, "--source-url", "https://example.com/", "-o"])
        .arg(file)
        .status()
        .unwrap();
    assert!(status.success());
}

#[tokio::test]
#[ignore = "needs NOSEWISE_MODEL_DIR and the importer"]
async fn source_files_to_answers() {
    let model = std::env::var_os("NOSEWISE_MODEL_DIR").expect("NOSEWISE_MODEL_DIR");
    let home = tempfile::tempdir().unwrap();
    let file = |name: &str| home.path().join(name);
    collect(
        "markdown",
        "rust-api-guidelines/src",
        "guidelines",
        &file("g.jsonl"),
    );
    collect(
        "skills",
        "anthropic-skills/skills",
        "skills",
        &file("s.jsonl"),
    );
    let with_model = || {
        let mut c = nosewise(home.path());
        c.env("NOSEWISE_MODEL_DIR", &model);
        c
    };
    let import = |name: &str| {
        let o = with_model().arg("import").arg(file(name)).output().unwrap();
        assert!(o.status.success(), "{}", stderr(&o));
    };
    import("g.jsonl");

    let mut serve = with_model();
    serve.arg("serve");
    let transport = TokioChildProcess::new(tokio::process::Command::from(serve)).unwrap();
    let client = ().serve(transport).await.unwrap();
    let ask = async |tool: &'static str, arguments: Value| {
        let arguments = arguments.as_object().unwrap().clone();
        let r = client
            .call_tool(CallToolRequestParams::new(tool).with_arguments(arguments))
            .await
            .unwrap();
        assert_eq!(r.is_error, Some(false), "{:?}", r.content);
        r.structured_content.unwrap()
    };

    let naming = json!({ "query": "what should I call a method that converts a value" });
    let r: SearchResponse = serde_json::from_value(ask("search", naming).await).unwrap();
    assert!(
        r.hits.iter().any(|h| h.reference == "guidelines:naming"),
        "{r:?}"
    );
    let at = r.hits[0].matches[0].content.clone().unwrap();
    let c = ask(
        "get_content",
        json!({ "ref": r.hits[0].reference, "path": at.path, "lines": at.lines }),
    )
    .await;
    assert!(!c["text"].as_str().unwrap().is_empty());

    // Another collection, imported by another process while this one serves.
    import("s.jsonl");
    let skill = json!({ "query": "write a skill", "kinds": ["skill"] });
    let r: SearchResponse = serde_json::from_value(ask("search", skill).await).unwrap();
    assert!(r.hits[0].reference.starts_with("skills:"), "{r:?}");
    client.cancel().await.unwrap();

    let doctor = with_model().arg("doctor").output().unwrap();
    assert!(doctor.status.success(), "{}", stdout(&doctor));
}
