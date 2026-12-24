//! What several processes see. Each other process is this test binary, run
//! again for the one ignored test [`child`] and driven over its pipes.

mod common;

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use common::*;
use nosewise_core::embed::{EmbedError, Embedder, Space, StubEmbedder};
use nosewise_store::{Searcher, StoreError, catalog_path};

const ROLE: &str = "NOSEWISE_TEST_ROLE";
const DIR: &str = "NOSEWISE_TEST_DIR";

fn say(line: &str) {
    let mut out = std::io::stdout();
    writeln!(out, "@{line}").unwrap();
    out.flush().unwrap();
}

fn hear() -> String {
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).unwrap();
    line.trim().to_owned()
}

/// Says that it is embedding and waits to be told to go on.
struct Paused(StubEmbedder);

impl Embedder for Paused {
    fn space(&self) -> &Space {
        self.0.space()
    }
    fn embed_documents(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
        say("embedding");
        assert_eq!(hear(), "go");
        self.0.embed_documents(texts)
    }
    fn embed_query(&self, text: &str) -> Result<Vec<f32>, EmbedError> {
        self.0.embed_query(text)
    }
}

#[test]
#[ignore = "started by the other tests"]
fn child() {
    let Ok(role) = std::env::var(ROLE) else {
        return;
    };
    let dir = std::env::var_os(DIR).unwrap();
    let dir = Path::new(&dir);
    match role.as_str() {
        "reader" => {
            let mut s = Searcher::open(dir).unwrap();
            say("open");
            loop {
                match hear().as_str() {
                    "search" => say(&search(&s, &ask("flour")).hits[0].matches[0].snippet),
                    "refresh" => say(&s.refresh().unwrap().to_string()),
                    _ => return,
                }
            }
        }
        "writer" => {
            let c = documents("child", &[("c", "flour from the child")]);
            let e = Paused(StubEmbedder::default());
            nosewise_store::import(dir, &c, &e, &mut |_, _| {}).unwrap();
            say("done");
        }
        "offline" => {
            import(dir, &documents("k", &[("bread", "flour")])).unwrap();
            import(dir, &documents("k", &[("bread", "flour water")])).unwrap();
            let s = Searcher::open(dir).unwrap();
            assert_eq!(refs(&search(&s, &ask("flour"))), ["k:bread"]);
            say("done");
        }
        other => panic!("unknown role {other}"),
    }
}

struct Other {
    process: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Other {
    fn start(role: &str, dir: &Path) -> Self {
        Self::spawn(
            Command::new(std::env::current_exe().unwrap()).env(ROLE, role),
            dir,
        )
    }

    fn spawn(command: &mut Command, dir: &Path) -> Self {
        let mut process = command
            .args(["--exact", "child", "--ignored", "--nocapture"])
            .env(DIR, dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        Other {
            stdin: process.stdin.take().unwrap(),
            stdout: BufReader::new(process.stdout.take().unwrap()),
            process,
        }
    }

    fn tell(&mut self, line: &str) {
        writeln!(self.stdin, "{line}").unwrap();
    }

    /// The next line the child said, among what the test runner prints.
    fn next(&mut self) -> String {
        let mut line = String::new();
        loop {
            line.clear();
            assert_ne!(
                self.stdout.read_line(&mut line).unwrap(),
                0,
                "the child ended"
            );
            if let Some((_, said)) = line.split_once('@') {
                return said.trim_end().to_owned();
            }
        }
    }

    fn ask(&mut self, line: &str) -> String {
        self.tell(line);
        self.next()
    }

    fn finish(mut self) {
        drop(self.stdin);
        assert!(self.process.wait().unwrap().success());
    }
}

#[test]
fn a_reader_in_another_process_answers_during_an_import_and_then_refreshes() {
    let dir = tempfile::tempdir().unwrap();
    import(dir.path(), &documents("k", &[("bread", "flour old")])).unwrap();
    let mut reader = Other::start("reader", dir.path());
    assert_eq!(reader.next(), "open");
    assert_eq!(reader.ask("search"), "flour old");

    // Another process is half way through an import.
    let mut writer = Other::start("writer", dir.path());
    assert_eq!(writer.next(), "embedding");
    assert_eq!(reader.ask("search"), "flour old");
    assert_eq!(reader.ask("refresh"), "false");
    assert_eq!(writer.ask("go"), "done");
    writer.finish();
    // Then a second import replaces what the reader has open.
    import(dir.path(), &documents("k", &[("bread", "flour new")])).unwrap();

    // It still answers from the old file, which has no name any more.
    assert_eq!(reader.ask("search"), "flour old");
    assert_eq!(reader.ask("refresh"), "true");
    assert_eq!(reader.ask("search"), "flour new");
    assert_eq!(reader.ask("refresh"), "false");
    reader.tell("end");
    reader.finish();
    assert_eq!(Searcher::open(dir.path()).unwrap().collections().len(), 2);
}

#[test]
fn a_second_writer_gets_a_clear_error() {
    let dir = tempfile::tempdir().unwrap();
    import(dir.path(), &documents("k", &[("bread", "flour")])).unwrap();
    let mut writer = Other::start("writer", dir.path());
    assert_eq!(writer.next(), "embedding");
    let error = import(dir.path(), &documents("k", &[("tea", "leaves")])).unwrap_err();
    assert!(matches!(error, StoreError::Busy(_)));
    assert!(
        error
            .to_string()
            .contains("another import or removal is running"),
        "{error}"
    );
    let error = nosewise_store::remove(dir.path(), "k").unwrap_err();
    assert!(matches!(error, StoreError::Busy(_)));
    // The refused writers did not disturb the first.
    assert_eq!(writer.ask("go"), "done");
    writer.finish();
    let s = Searcher::open(dir.path()).unwrap();
    assert_eq!(refs(&search(&s, &ask("child"))).len(), 2);
    assert_eq!(files(dir.path()), CLEAN);
}

#[test]
fn a_killed_writer_leaves_no_lock_and_its_files_are_cleaned_up() {
    let dir = tempfile::tempdir().unwrap();
    import(dir.path(), &documents("k", &[("bread", "flour")])).unwrap();
    let before = fs::read(catalog_path(dir.path())).unwrap();
    let mut writer = Other::start("writer", dir.path());
    assert_eq!(writer.next(), "embedding");
    writer.process.kill().unwrap();
    writer.process.wait().unwrap();
    assert_eq!(files(dir.path()).len(), 3, "a build folder should be left");
    assert_eq!(fs::read(catalog_path(dir.path())).unwrap(), before);
    let s = Searcher::open(dir.path()).unwrap();
    assert_eq!(refs(&search(&s, &ask("flour"))), ["k:bread"]);
    import(dir.path(), &documents("k", &[("tea", "leaves")])).unwrap();
    assert_eq!(files(dir.path()), CLEAN);
}

/// DuckDB puts extensions in `~/.duckdb`. With a new home, any download shows.
#[test]
fn nothing_is_written_outside_the_catalog_folder() {
    let home = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .env(ROLE, "offline")
        .env("HOME", home.path())
        .env("USERPROFILE", home.path())
        .current_dir(home.path());
    let mut other = Other::spawn(&mut command, dir.path());
    assert_eq!(other.next(), "done");
    other.finish();
    assert_eq!(files(home.path()), Vec::<String>::new());
    assert_eq!(files(dir.path()), CLEAN);
}
