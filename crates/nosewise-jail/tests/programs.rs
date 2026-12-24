//! Each program runs in a jail that kills it at the first attempt, so these
//! tests see what it does and not only what it reports.
//!
//! They use the programs of other crates, which `cargo test --workspace` builds.
#![cfg(any(target_os = "linux", target_os = "macos"))]

use std::fs;
use std::io::Write;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use nosewise_core::collection::Collection;
use nosewise_core::embed::StubEmbedder;
use serde_json::{Value, json};

const JAIL: &str = env!("CARGO_BIN_EXE_nosewise-jail");

fn built(name: &str) -> PathBuf {
    let path = Path::new(JAIL).with_file_name(name);
    assert!(path.exists(), "run `cargo test --workspace`: no {name}");
    path
}

fn jailed(denied: &str, program: &Path) -> Command {
    let mut c = Command::new(JAIL);
    c.arg(denied).arg(program);
    c
}

fn fixture(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(path)
}

fn ok(o: Output) -> Output {
    let error = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success(), "{}: {error}", o.status);
    o
}

/// The importers and their arguments, without `-o FILE`.
fn importers() -> [(PathBuf, Vec<PathBuf>); 3] {
    let markdown = fixture("rust-api-guidelines/src");
    let skills = fixture("anthropic-skills/skills");
    let options = |s: &str| s.split(' ').map(PathBuf::from).collect::<Vec<_>>();
    let mut pscat = options("--revision a684c21a4d44d6e4f0463cb53ebbe90b2bc40989 --source");
    pscat.push(fixture("pscat/src"));
    pscat.push("--capabilities".into());
    pscat.push(fixture("pscat/capabilities.json"));
    [
        (
            built("nosewise-import"),
            [options("markdown --id guide"), vec![markdown]].concat(),
        ),
        (
            built("nosewise-import"),
            [options("skills --id skills"), vec![skills]].concat(),
        ),
        (built("nosewise-import-pscat"), pscat),
    ]
}

/// Without this, the other tests would also pass in a jail that does nothing.
#[test]
fn the_jail_kills_what_it_denies() {
    for denied in ["network", "processes"] {
        let attempt = format!("try-{denied}");
        ok(Command::new(JAIL).arg(&attempt).output().unwrap());
        let o = jailed(denied, JAIL.as_ref())
            .arg(&attempt)
            .output()
            .unwrap();
        // SIGSYS from seccomp, SIGKILL from the macOS sandbox.
        let signal = if cfg!(target_os = "linux") { 31 } else { 9 };
        assert_eq!(o.status.signal(), Some(signal), "{denied}: {o:?}");
        assert_eq!(o.stdout == b"thread\n", denied == "processes");
    }
}

#[test]
fn importers_start_no_process_and_open_no_connection() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("out.jsonl");
    for (program, args) in importers() {
        for denied in ["processes", "network"] {
            let mut c = jailed(denied, &program);
            ok(c.args(&args).arg("-o").arg(&file).output().unwrap());
            let collection = Collection::read(&fs::read(&file).unwrap()[..]).unwrap();
            assert!(!collection.records.is_empty());
            fs::remove_file(&file).unwrap();
        }
    }
}

/// Writes the guidelines as a collection file.
fn guide(file: &Path) {
    let (program, args) = &importers()[0];
    let mut c = Command::new(program);
    ok(c.args(args).arg("-o").arg(file).output().unwrap());
}

/// Everything but the model, which CI does not have: the server, the catalog
/// and the ranking. The program without a model has to say so, not fetch it.
#[test]
fn searching_opens_no_connection() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("guide.jsonl");
    guide(&file);
    let collection = Collection::read(&fs::read(&file).unwrap()[..]).unwrap();
    let embedder = StubEmbedder::default();
    nosewise_store::import(dir.path(), &collection, &embedder, &mut |_, _| {}).unwrap();

    let mut server = jailed("network", &built("examples/stub-server"))
        .arg(dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let call = |id: u32, tool: &str, arguments: Value| {
        json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": { "name": tool, "arguments": arguments } })
    };
    let mut stdin = server.stdin.take().unwrap();
    for message in [
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-11-25", "capabilities": {},
            "clientInfo": { "name": "raw", "version": "0" } } }),
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        call(
            2,
            "search",
            json!({ "query": "name of a conversion method" }),
        ),
        call(3, "describe", json!({ "ref": "guide:naming" })),
        call(
            4,
            "get_content",
            json!({ "ref": "guide:naming", "path": "naming.md" }),
        ),
    ] {
        writeln!(stdin, "{message}").unwrap();
    }
    drop(stdin);
    let o = ok(server.wait_with_output().unwrap());
    let answers: Vec<Value> = String::from_utf8(o.stdout)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    for id in [2, 3, 4] {
        let answer = answers.iter().find(|a| a["id"] == id).unwrap();
        assert_eq!(answer["result"]["isError"], false, "{answer}");
    }

    let o = jailed("network", &built("nosewise"))
        .args(["search", "a name", "--model-dir", "none", "--dir"])
        .arg(dir.path())
        .output()
        .unwrap();
    let error = String::from_utf8_lossy(&o.stderr);
    assert!(
        error.starts_with("error: no_model"),
        "{}: {error}",
        o.status
    );
}

#[test]
#[ignore = "needs NOSEWISE_MODEL_DIR"]
fn searching_with_the_model_opens_no_connection() {
    std::env::var_os("NOSEWISE_MODEL_DIR").expect("NOSEWISE_MODEL_DIR");
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("guide.jsonl");
    guide(&file);
    let nosewise = |args: &[&str]| {
        let mut c = jailed("network", &built("nosewise"));
        ok(c.args(args).arg("--dir").arg(dir.path()).output().unwrap())
    };
    nosewise(&["import", file.to_str().unwrap()]);
    let o = nosewise(&["search", "what should I call a method that converts"]);
    assert!(
        String::from_utf8(o.stdout)
            .unwrap()
            .contains("guide:naming")
    );
}
