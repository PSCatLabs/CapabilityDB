//! The built program, without a model: everything but `import` and `search`.

mod common;

use std::fs;

use common::*;
use serde_json::Value;

fn json(o: &std::process::Output) -> Value {
    assert!(o.status.success(), "{}", stderr(o));
    serde_json::from_slice(&o.stdout).unwrap()
}

/// The code of the error on stderr, and the exit code.
fn failure(o: &std::process::Output) -> (String, i32) {
    let e = stderr(o);
    assert!(o.stdout.is_empty(), "{}", stdout(o));
    let code = e.strip_prefix("error: ").expect(&e).split(':').next();
    (code.unwrap().to_owned(), o.status.code().unwrap())
}

#[test]
fn reading_commands_print_text_and_json() {
    let dir = tempfile::tempdir().unwrap();
    import(dir.path(), &bakery());

    let list = run(dir.path(), &["list"]);
    assert_eq!(
        stdout(&list),
        "bakery  The bakery collection  (2 recipe; 2 records)\n"
    );
    let list = json(&run(dir.path(), &["list", "--json"]));
    assert_eq!(list[0]["kinds"]["recipe"], 2);

    let text = stdout(&run(dir.path(), &["describe", "bakery:bread"]));
    assert!(text.contains("(recipe)  About bread"), "{text}");
    assert!(text.contains("main.md  47 bytes"), "{text}");
    let d = json(&run(dir.path(), &["describe", "bakery:bread", "--json"]));
    assert_eq!(d["ref"], "bakery:bread");

    let get = |more: &[&str]| {
        run(
            dir.path(),
            &[&["get", "bakery:bread", "main.md"], more].concat(),
        )
    };
    let whole = "Knead the dough.\nLet it rise until it doubles.\n";
    assert_eq!(stdout(&get(&[])), whole);
    assert_eq!(stdout(&get(&["--lines", "2"])), &whole[17..]);
    assert_eq!(stdout(&get(&["--lines", "2-"])), &whole[17..]);
    assert_eq!(stdout(&get(&["--lines", "1-1"])), &whole[..17]);
    let page = json(&get(&["--json", "--max-chars", "20"]));
    assert_eq!(
        (&page["text"], &page["next_line"]),
        (&whole[..17].into(), &2.into())
    );
}

#[test]
fn get_gives_a_long_file_whole() {
    let dir = tempfile::tempdir().unwrap();
    let text = "0123456789 é\n".repeat(20_000);
    let mut c = collection("big", &[("file", "document", "short")]);
    c.contents = vec![common::file("file", "main.md", &text)];
    import(dir.path(), &c);
    let o = run(dir.path(), &["get", "big:file", "main.md"]);
    assert!(stdout(&o) == text, "{}", stderr(&o));
}

#[test]
fn errors_have_a_code_an_exit_code_and_advice() {
    let dir = tempfile::tempdir().unwrap();
    let o = run(dir.path(), &["list"]);
    assert_eq!(failure(&o), ("no_catalog".into(), 4));
    assert!(stderr(&o).contains("import a collection first"));

    import(dir.path(), &bakery());
    for (args, code, exit) in [
        (&["describe", "bakery:pie"][..], "not_found", 3),
        (&["describe", "pie"], "invalid_request", 2),
        (&["get", "bakery:bread", "other.md"], "not_found", 3),
        (
            &["get", "bakery:bread", "main.md", "--lines", "9"],
            "invalid_request",
            2,
        ),
        (&["remove", "smithy"], "not_found", 3),
        (&["search", "dough"], "no_model", 4),
        (&["import", "missing.jsonl"], "io", 1),
    ] {
        assert_eq!(
            failure(&run(dir.path(), args)),
            (code.into(), exit),
            "{args:?}"
        );
    }
    let o = run(dir.path(), &["search", "dough"]);
    assert!(
        stderr(&o).contains("nosewise model fetch"),
        "{}",
        stderr(&o)
    );

    // Wrong usage, found by the argument parser.
    for args in [
        &["search"][..],
        &["get", "a:b", "c", "--lines", "x"],
        &["search", "x", "--runtime", "node"],
        &["get", "a:b", "c", "--max-chars", "5"],
    ] {
        assert_eq!(run(dir.path(), args).status.code(), Some(2), "{args:?}");
    }
}

#[test]
fn import_checks_every_file_before_the_model_and_the_catalog() {
    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name).display().to_string();
    let (good, bad) = (path("good.jsonl"), path("bad.jsonl"));
    write(good.as_ref(), &bakery());
    fs::write(&bad, "{}\n").unwrap();

    let o = run(dir.path(), &["import", &good, &bad]);
    assert_eq!(failure(&o), ("invalid_collection".into(), 2));
    assert!(stderr(&o).contains("bad.jsonl"));
    let o = run(dir.path(), &["import", &good, &good]);
    assert_eq!(failure(&o), ("invalid_request".into(), 2));
    let o = run(dir.path(), &["import", &good]);
    assert_eq!(failure(&o), ("no_model".into(), 4));
    assert!(!nosewise_store::catalog_path(dir.path()).exists());
}

#[test]
fn remove_and_model_path_need_no_model() {
    let dir = tempfile::tempdir().unwrap();
    import(dir.path(), &bakery());
    assert!(run(dir.path(), &["remove", "bakery"]).status.success());
    assert!(stdout(&run(dir.path(), &["list"])).starts_with("No collections."));

    let default = stdout(&run(dir.path(), &["model", "path"]));
    assert!(default.starts_with(&dir.path().display().to_string()));
    let o = run(dir.path(), &["model", "path", "--json", "--model-dir", "m"]);
    let v = json(&o);
    assert_eq!((&v["path"], &v["exists"]), (&"m".into(), &false.into()));
}

#[test]
fn doctor_says_what_is_missing() {
    let dir = tempfile::tempdir().unwrap();
    import(dir.path(), &bakery());
    let o = run(dir.path(), &["doctor", "--json"]);
    assert_eq!(o.status.code(), Some(4));
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["catalog"]["ok"], true);
    assert_eq!(v["model"]["ok"], false);
    assert!(
        v["model"]["detail"]
            .as_str()
            .unwrap()
            .starts_with("no_model")
    );
    assert_eq!(v["search"]["ok"], false);
    let text = stdout(&run(dir.path(), &["doctor"]));
    assert!(
        text.contains("ok   catalog: 1 collections, 2 records"),
        "{text}"
    );
    assert!(text.contains("FAIL model: no_model"), "{text}");
}

/// `script` runs the program on a terminal of its own.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn a_terminal_gets_no_control_characters() {
    let dir = tempfile::tempdir().unwrap();
    let text = "a\u{1b}]0;title\u{7}b\u{9b}2J\u{202e}c\n";
    let mut c = collection("odd", &[("file", "document", "x")]);
    c.contents = vec![common::file("file", "main.md", text)];
    import(dir.path(), &c);
    let args = ["get", "odd:file", "main.md"];
    assert_eq!(stdout(&run(dir.path(), &args)), text);

    let program = env!("CARGO_BIN_EXE_nosewise");
    let mut script = std::process::Command::new("script");
    if cfg!(target_os = "macos") {
        script.args(["-q", "/dev/null", program]).args(args);
    } else {
        let line = format!("'{program}' {}", args.join(" "));
        script.args(["-qec", &line, "/dev/null"]);
    }
    script.env("NOSEWISE_HOME", dir.path());
    let shown = stdout(&script.stdin(std::process::Stdio::null()).output().unwrap());
    let clean = "a\u{fffd}]0;title\u{fffd}b\u{fffd}2J\u{fffd}c";
    assert!(shown.contains(clean), "{shown:?}");
}
