#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use nosewise_core::collection::{
    Collection, Content, ContentRef, FORMAT, Header, Record, Resource, sha256_hex,
};
use nosewise_core::embed::StubEmbedder;

/// A collection of one resource for each `(id, kind, text)`. The text is the
/// resource's only file and its only record.
pub fn collection(id: &str, resources: &[(&str, &str, &str)]) -> Collection {
    let mut c = Collection {
        header: Header {
            format: FORMAT.into(),
            id: id.into(),
            title: format!("The {id} collection"),
            ..Default::default()
        },
        ..Default::default()
    };
    for &(name, kind, text) in resources {
        c.resources.push(Resource {
            id: name.into(),
            kind: kind.into(),
            title: format!("About {name}"),
            summary: format!("Summary of {name}"),
            ..Default::default()
        });
        c.records.push(Record {
            id: format!("{name}#1"),
            resource: name.into(),
            role: "section".into(),
            title: "All of it".into(),
            text: text.into(),
            content: Some(ContentRef {
                path: "main.md".into(),
                lines: Some((1, text.lines().count().max(1) as u32)),
            }),
            ..Default::default()
        });
        c.contents.push(file(name, "main.md", text));
    }
    c
}

pub fn file(resource: &str, path: &str, text: &str) -> Content {
    Content {
        resource: resource.into(),
        path: path.into(),
        media_type: "text/markdown".into(),
        sha256: sha256_hex(text.as_bytes()),
        bytes: text.len() as u64,
        text: Some(text.into()),
        url: None,
    }
}

pub fn bakery() -> Collection {
    collection(
        "bakery",
        &[
            (
                "bread",
                "recipe",
                "Knead the dough.\nLet it rise until it doubles.\n",
            ),
            (
                "cake",
                "recipe",
                "Whisk eggs and sugar.\nBake until golden.\n",
            ),
        ],
    )
}

pub fn import(dir: &Path, c: &Collection) {
    nosewise_store::import(dir, c, &StubEmbedder::default(), &mut |_, _| {}).unwrap();
}

/// The real program, with no setting of the person who runs the tests.
pub fn nosewise(dir: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_nosewise"));
    c.env("NOSEWISE_HOME", dir).env_remove("NOSEWISE_MODEL_DIR");
    c
}

pub fn run(dir: &Path, args: &[&str]) -> Output {
    nosewise(dir).args(args).output().unwrap()
}

pub fn stdout(o: &Output) -> String {
    String::from_utf8(o.stdout.clone()).unwrap()
}

pub fn stderr(o: &Output) -> String {
    String::from_utf8(o.stderr.clone()).unwrap()
}

/// The server of `examples/stub-server.rs`. Cargo gives no path to an example.
/// `cargo test` builds examples, but not with `--test NAME`.
pub fn stub_server() -> PathBuf {
    let deps = std::env::current_exe().unwrap();
    let path = deps
        .ancestors()
        .nth(2)
        .unwrap()
        .join("examples")
        .join(format!("stub-server{}", std::env::consts::EXE_SUFFIX));
    assert!(path.exists(), "run `cargo test` without --test first");
    path
}

pub fn write(path: &Path, c: &Collection) {
    c.write(fs::File::create(path).unwrap()).unwrap();
}
