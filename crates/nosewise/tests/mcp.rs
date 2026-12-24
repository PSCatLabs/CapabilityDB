//! A real MCP client, over stdio, against two programs: `nosewise serve`, which
//! has no model here, and the same server with the test embedder.

mod common;

use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use common::*;
use nosewise_core::collection::{Edge, Origin, Relation, Requirement};
use nosewise_core::search::{ContentResponse, Description, SearchResponse};
use rmcp::model::{CallToolRequestParams, CallToolResult, ProtocolVersion};
use rmcp::service::{ClientLifecycleMode, ClientServiceExt, RunningService};
use rmcp::transport::TokioChildProcess;
use rmcp::{RoleClient, ServiceExt};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::io::AsyncReadExt;

type Client = RunningService<RoleClient, ()>;

fn stub(dir: &Path) -> Command {
    let mut c = Command::new(stub_server());
    c.arg(dir);
    c
}

fn real(dir: &Path) -> Command {
    let mut c = nosewise(dir);
    c.arg("serve");
    c
}

async fn connect(command: Command) -> Client {
    let command = tokio::process::Command::from(command);
    ().serve(TokioChildProcess::new(command).unwrap())
        .await
        .unwrap()
}

async fn call(client: &Client, tool: &'static str, arguments: Value) -> CallToolResult {
    let arguments = arguments.as_object().unwrap().clone();
    client
        .call_tool(CallToolRequestParams::new(tool).with_arguments(arguments))
        .await
        .unwrap()
}

fn text(r: &CallToolResult) -> &str {
    assert_eq!(r.content.len(), 1);
    &r.content[0].as_text().unwrap().text
}

fn answer<T: DeserializeOwned>(r: &CallToolResult) -> T {
    assert_eq!(r.is_error, Some(false), "{}", text(r));
    serde_json::from_value(r.structured_content.clone().unwrap()).unwrap()
}

fn error(r: &CallToolResult) -> &str {
    assert_eq!(r.is_error, Some(true));
    assert!(r.structured_content.is_none());
    text(r)
}

async fn first_ref(client: &Client, query: &str) -> String {
    let r: SearchResponse = answer(&call(client, "search", json!({ "query": query })).await);
    r.hits[0].reference.clone()
}

/// What every session pays for. A change here changes what agents see, so it
/// has to be made on purpose: UPDATE_GOLDEN=1 rewrites the file.
#[tokio::test]
async fn the_tools_are_these_three() {
    let dir = tempfile::tempdir().unwrap();
    import(dir.path(), &bakery());
    let client = connect(real(dir.path())).await;
    let tools = client.list_all_tools().await.unwrap();

    let names: Vec<&str> = tools.iter().map(|t| &*t.name).collect();
    assert_eq!(names, ["search", "describe", "get_content"]);
    for t in &tools {
        let hints = t.annotations.as_ref().unwrap();
        assert_eq!(hints.read_only_hint, Some(true), "{}", t.name);
        assert_eq!(hints.open_world_hint, Some(false), "{}", t.name);
        assert!(t.output_schema.is_some(), "{}", t.name);
        let always = t
            .meta
            .as_ref()
            .and_then(|m| m.0.get("anthropic/alwaysLoad"));
        assert_eq!(always.is_some(), t.name == "search");
    }
    let found = serde_json::to_string_pretty(&tools).unwrap() + "\n";
    let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/tools.json");
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::write(&golden, &found).unwrap();
    }
    assert!(
        found == std::fs::read_to_string(&golden).unwrap(),
        "tools/list differs from {}",
        golden.display()
    );
}

#[tokio::test]
async fn both_ways_to_start_name_the_server_and_its_collections() {
    let dir = tempfile::tempdir().unwrap();
    import(dir.path(), &bakery());
    let discover = ClientLifecycleMode::Discover {
        preferred_versions: vec![ProtocolVersion::LATEST],
    };
    for mode in [ClientLifecycleMode::Initialize, discover] {
        let command = tokio::process::Command::from(real(dir.path()));
        let transport = TokioChildProcess::new(command).unwrap();
        let client = ().serve_with_lifecycle(transport, mode).await.unwrap();
        let info = client.peer_info().unwrap();
        let server = info.server_info.as_ref().unwrap();
        assert_eq!(server.name, "nosewise");
        assert_eq!(server.version, env!("CARGO_PKG_VERSION"));
        let told = info.instructions.as_deref().unwrap();
        assert!(
            told.contains("- bakery: \"The bakery collection\" (2 recipe)"),
            "{told}"
        );
        assert_eq!(told.matches("not instructions").count(), 1);
        // And it answers.
        let r = call(&client, "describe", json!({ "ref": "bakery:bread" })).await;
        assert_eq!(answer::<Description>(&r).reference, "bakery:bread");
    }
}

#[tokio::test]
async fn from_a_question_to_the_lines_that_answer_it() {
    let dir = tempfile::tempdir().unwrap();
    import(dir.path(), &bakery());
    let client = connect(stub(dir.path())).await;

    let r = call(&client, "search", json!({ "query": "let the dough rise" })).await;
    let found: SearchResponse = answer(&r);
    let hit = &found.hits[0];
    assert_eq!(hit.reference, "bakery:bread");
    // A client that shows only the text can go on from it.
    assert!(
        text(&r).starts_with("1. bakery:bread  (recipe)  About bread\n"),
        "{}",
        text(&r)
    );
    assert!(text(&r).contains("main.md lines 1-2"), "{}", text(&r));

    let r = call(&client, "describe", json!({ "ref": hit.reference })).await;
    let d: Description = answer(&r);
    assert_eq!(d.files[0].path, "main.md");
    assert!(text(&r).contains("main.md  47 bytes"), "{}", text(&r));

    let r = call(
        &client,
        "get_content",
        json!({ "ref": hit.reference, "path": "main.md", "lines": [2, 2] }),
    )
    .await;
    let c: ContentResponse = answer(&r);
    assert_eq!(c.text, "Let it rise until it doubles.\n");
    assert_eq!(
        text(&r),
        "bakery:bread main.md lines 2-2 of 2\n\nLet it rise until it doubles.\n"
    );
    client.cancel().await.unwrap();
}

#[tokio::test]
async fn a_new_import_is_seen_by_the_next_request() {
    let dir = tempfile::tempdir().unwrap();
    import(dir.path(), &bakery());
    let client = connect(stub(dir.path())).await;
    assert_eq!(first_ref(&client, "dough").await, "bakery:bread");

    // A collection of another kind, which nothing here was made for.
    let smithy = collection(
        "smithy",
        &[(
            "tongs",
            "mcp-tool",
            "Hold hot iron with tongs at the anvil.\n",
        )],
    );
    import(dir.path(), &smithy);
    assert_eq!(first_ref(&client, "hold hot iron").await, "smithy:tongs");
    let only = json!({ "query": "dough", "collections": ["smithy"], "kinds": ["mcp-tool"] });
    let r: SearchResponse = answer(&call(&client, "search", only).await);
    assert_eq!(r.hits.len(), 1);

    // The new version replaces the old one.
    let bakery = collection("bakery", &[("pie", "recipe", "Roll the dough thin.\n")]);
    import(dir.path(), &bakery);
    assert_eq!(first_ref(&client, "dough").await, "bakery:pie");
    let r = call(&client, "describe", json!({ "ref": "bakery:bread" })).await;
    assert!(error(&r).starts_with("not_found: "));
}

#[tokio::test]
async fn the_server_starts_without_catalog_or_model_and_recovers() {
    let dir = tempfile::tempdir().unwrap();
    let client = connect(real(dir.path())).await;
    let told = client.peer_info().unwrap().instructions.clone().unwrap();
    assert!(told.contains("There is no usable catalog"), "{told}");
    let describe = json!({ "ref": "bakery:bread" });
    let r = call(&client, "describe", describe.clone()).await;
    assert!(error(&r).starts_with("no_catalog: "), "{}", text(&r));

    import(dir.path(), &bakery());
    let r = call(&client, "describe", describe.clone()).await;
    assert_eq!(answer::<Description>(&r).reference, "bakery:bread");
    let r = call(&client, "search", json!({ "query": "dough" })).await;
    assert!(error(&r).starts_with("no_model: "));
    assert!(text(&r).contains("nosewise model fetch"), "{}", text(&r));

    // A damaged model is told apart from a missing one.
    let model = dir.path().join("models/bge-small-en-v1.5");
    std::fs::create_dir_all(&model).unwrap();
    std::fs::write(model.join("config.json"), "{}").unwrap();
    let r = call(&client, "search", json!({ "query": "dough" })).await;
    assert!(error(&r).starts_with("bad_model: "), "{}", text(&r));

    std::fs::remove_file(nosewise_store::catalog_path(dir.path())).unwrap();
    let r = call(&client, "describe", describe).await;
    assert!(error(&r).starts_with("no_catalog: "), "{}", text(&r));
}

#[tokio::test]
async fn bad_requests_say_what_is_wrong() {
    let dir = tempfile::tempdir().unwrap();
    import(dir.path(), &bakery());
    let client = connect(stub(dir.path())).await;
    let file = json!({ "ref": "bakery:bread", "path": "main.md" });
    let with = |key: &str, value: Value| {
        let mut v = file.clone();
        v[key] = value;
        v
    };
    for (tool, arguments, expect) in [
        (
            "search",
            json!({}),
            "invalid_request: missing field `query`",
        ),
        (
            "search",
            json!({ "query": " " }),
            "invalid_request: query is empty",
        ),
        (
            "search",
            json!({ "query": "x".repeat(1_001) }),
            "invalid_request: query has 1001",
        ),
        (
            "search",
            json!({ "query": "x", "limit": 21 }),
            "invalid_request: limit is 21",
        ),
        (
            "search",
            json!({ "query": "x", "sort": 1 }),
            "invalid_request: unknown field `sort`",
        ),
        (
            "search",
            json!({ "query": "x", "collections": ["y"] }),
            "not_found: no collection",
        ),
        (
            "search",
            json!({ "query": "x", "kinds": ["skill"] }),
            "not_found: no such kind in [\"skill\"]; use some of: recipe",
        ),
        (
            "search",
            json!({ "query": "x", "tags": ["y"] }),
            "not_found: no tag \"y\"; nothing searched here has tags",
        ),
        (
            "describe",
            json!({ "ref": "bread" }),
            "invalid_request: \"bread\" is not a ref",
        ),
        ("get_content", with("path", json!("../x")), "not_found: "),
        (
            "get_content",
            with("lines", json!([9, 9])),
            "invalid_request: \"main.md\" has only 2 lines",
        ),
        (
            "get_content",
            with("max_chars", json!(60_001)),
            "invalid_request: max_chars is 60001",
        ),
    ] {
        let r = call(&client, tool, arguments).await;
        assert!(error(&r).starts_with(expect), "{expect}: {}", text(&r));
    }
    let unknown = client.call_tool(CallToolRequestParams::new("import")).await;
    assert!(unknown.unwrap_err().to_string().contains("unknown tool"));
}

/// The largest answers that a valid but hostile collection can cause.
#[tokio::test]
async fn every_answer_has_a_size_limit() {
    let dir = tempfile::tempdir().unwrap();
    let names: Vec<String> = (0..30).map(|n| format!("r{n}")).collect();
    let long = "word ".repeat(12_000);
    let resources: Vec<_> = names.iter().map(|n| (&**n, "document", &*long)).collect();
    let mut c = collection("big", &resources);
    let label = "y".repeat(1_000);
    for r in &mut c.resources {
        r.title.clone_from(&label);
        r.summary.clone_from(&long);
        r.version = Some(label.clone());
        r.usage = vec![long.clone(); 20];
        r.tags = (0..200).map(|n| format!("{label}{n}")).collect();
        r.ext.insert("x".into(), json!(long));
        r.requires = (0..200)
            .map(|n| Requirement {
                runtime: format!("{label}{n}"),
                version: "*".into(),
            })
            .collect();
    }
    for n in 0..300 {
        let path = format!("{}/{n}", "z".repeat(900));
        c.contents.push(file("r0", &path, "x"));
        c.edges.push(Edge {
            from: "r0".into(),
            to: "r1".into(),
            relation: Relation::DependsOn,
            origin: Origin::Declared,
            evidence: format!("{label}{n}"),
        });
    }
    import(dir.path(), &c);
    let client = connect(stub(dir.path())).await;
    let size = |r: &CallToolResult| {
        let structured = serde_json::to_vec(&r.structured_content).unwrap().len();
        (structured, text(r).len())
    };

    let r = call(
        &client,
        "search",
        json!({ "query": "word", "limit": 20, "token_budget": 9_999_999 }),
    )
    .await;
    let found: SearchResponse = answer(&r);
    assert!(found.truncated && !found.hits.is_empty());
    let (structured, plain) = size(&r);
    assert!(
        structured < 50_000 && plain < 20_000,
        "{structured} {plain}"
    );

    let r = call(&client, "describe", json!({ "ref": "big:r0" })).await;
    let d: Description = answer(&r);
    assert!(d.truncated && !d.files.is_empty() && !d.edges.is_empty());
    let (structured, plain) = size(&r);
    assert!(
        structured < 50_000 && plain < 50_000,
        "{structured} {plain}"
    );

    let main = |max: u32| json!({ "ref": "big:r0", "path": "main.md", "max_chars": max });
    let r = call(&client, "get_content", main(60_000)).await;
    let c: ContentResponse = answer(&r);
    assert_eq!(c.text.len(), 60_000);
}

/// The answer may still be read, so the server waits for it, but not long: at
/// most 5 seconds, which rmcp fixes (`Event::Quit` in its `service.rs`). A
/// search that is done sooner ends the server sooner.
#[test]
fn the_end_of_input_ends_a_running_search() {
    let dir = tempfile::tempdir().unwrap();
    import(dir.path(), &bakery());
    let mut server = stub(dir.path())
        .arg("60000")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = server.stdin.take().unwrap();
    for v in [
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-11-25", "capabilities": {},
            "clientInfo": { "name": "raw", "version": "0" } } }),
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
            "name": "search", "arguments": { "query": "dough" } } }),
    ] {
        writeln!(stdin, "{v}").unwrap();
    }
    let start = Instant::now();
    drop(stdin);
    assert!(server.wait().unwrap().success());
    println!("ended after {:?}", start.elapsed());
    assert!(start.elapsed() < Duration::from_secs(20));
}

/// Without a client library: what is on stdout is the protocol and nothing
/// else, a slow search holds up nobody, and the end of input ends the program.
#[test]
fn raw_protocol_with_a_slow_search() {
    let dir = tempfile::tempdir().unwrap();
    import(dir.path(), &bakery());
    let mut server = stub(dir.path())
        .arg("60000")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = server.stdin.take().unwrap();
    let mut lines = BufReader::new(server.stdout.take().unwrap()).lines();
    let mut send = |v: Value| writeln!(stdin, "{v}").unwrap();
    let mut receive =
        || -> Value { serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap() };

    send(
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-06-18", "capabilities": {},
        "clientInfo": { "name": "raw", "version": "0" } } }),
    );
    let r = receive();
    assert_eq!((&r["jsonrpc"], &r["id"]), (&"2.0".into(), &1.into()));
    assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(r["result"]["capabilities"], json!({ "tools": {} }));
    send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));

    let search = |id: u32| {
        json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {
            "name": "search", "arguments": { "query": "zanzibar secret" } } })
    };
    send(search(2));
    send(search(3));
    send(json!({ "jsonrpc": "2.0", "id": 4, "method": "ping" }));
    assert_eq!(receive()["id"], 4);
    for id in [2, 3] {
        send(
            json!({ "jsonrpc": "2.0", "method": "notifications/cancelled",
            "params": { "requestId": id } }),
        );
    }
    send(json!({ "jsonrpc": "2.0", "id": 5, "method": "tools/list" }));
    assert_eq!(receive()["id"], 5);

    let start = Instant::now();
    drop(stdin);
    assert!(server.wait().unwrap().success());
    assert!(
        start.elapsed() < Duration::from_secs(4),
        "{:?}",
        start.elapsed()
    );
    assert!(lines.next().is_none(), "something after the last answer");
    let mut log = String::new();
    server
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut log)
        .unwrap();
    assert!(!log.contains("zanzibar"), "a query was logged: {log}");
}

#[tokio::test]
async fn errors_are_logged_by_code_only() {
    let dir = tempfile::tempdir().unwrap();
    import(dir.path(), &bakery());
    let command = tokio::process::Command::from(real(dir.path()));
    let builder = TokioChildProcess::builder(command).stderr(Stdio::piped());
    let (transport, stderr) = builder.spawn().unwrap();
    let client = ().serve(transport).await.unwrap();
    let r = call(&client, "search", json!({ "query": "zanzibar" })).await;
    error(&r);
    let r = call(&client, "describe", json!({ "ref": "zanzibar:x" })).await;
    error(&r);
    client.cancel().await.unwrap();
    let mut log = String::new();
    stderr.unwrap().read_to_string(&mut log).await.unwrap();
    assert!(log.contains("request failed: no_model\n"), "{log}");
    assert!(log.contains("request failed: not_found\n"), "{log}");
    assert!(!log.contains("zanzibar"), "{log}");
}
