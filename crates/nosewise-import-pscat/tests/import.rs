use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;
use nosewise_core::collection::{Collection, Origin, Relation};
use nosewise_import::text::Size;
use nosewise_import::{Warnings, output};
use nosewise_import_pscat::{Options, import};

const REVISION: &str = "a684c21a4d44d6e4f0463cb53ebbe90b2bc40989";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read_at(source: &Path, capabilities: &str, revision: &str) -> Result<(Collection, Vec<String>)> {
    let options = Options {
        id: "pscat",
        title: "PSCat",
        url: "https://github.com/PSCatLabs/pscat",
        revision,
    };
    let mut warnings = Warnings::default();
    let mut out = import(source, capabilities, &options, &mut warnings)?;
    output::tidy(&mut out, &mut warnings);
    out.validate()?;
    Ok((out, warnings.0))
}

fn read(source: &Path, capabilities: &str) -> (Collection, Vec<String>) {
    read_at(source, capabilities, REVISION).unwrap()
}

fn fixture() -> (Collection, Vec<String>) {
    let dir = root().join("fixtures/pscat");
    let capabilities = fs::read_to_string(dir.join("capabilities.json")).unwrap();
    read(&dir.join("src"), &capabilities)
}

fn write(dir: &Path, path: &str, text: impl AsRef<[u8]>) {
    let path = dir.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// The files that have to exist, with nothing in them to import.
fn small_tree(dir: &Path) {
    write(dir, "Cargo.toml", "[package]\nversion = \"0.8.0\"\n");
    write(dir, "gallery/manifest.json", "{}");
    let licenses = r#"{"schema":"pscat-asset-licenses/1","entries":[
        {"id":"glyphs","paths":["lib/glyphs.ps"],"license":"OFL-1.1","copyright":"Someone"},
        {"id":"lib","paths":["lib/**"],"license":"MIT"}]}"#;
    write(dir, "licenses/assets.json", licenses);
}

fn capabilities(rows: &str) -> String {
    format!(r#"{{"pscat_version":"0.8.0","capabilities":[{rows}]}}"#)
}

/// Set `UPDATE_GOLDEN=1` to rewrite the file after a deliberate change.
#[test]
fn the_fixture_gives_the_same_collection_every_time() {
    let (c, warnings) = fixture();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    let got = output::outline(&c).unwrap();
    assert_eq!(got, output::outline(&fixture().0).unwrap());
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/pscat.txt");
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        fs::write(&path, &got).unwrap();
    }
    let want = fs::read_to_string(&path).unwrap();
    for (got, want) in got.lines().zip(want.lines()) {
        assert_eq!(got, want);
    }
    assert_eq!(got.lines().count(), want.lines().count());
}

#[test]
fn a_procedure_keeps_its_name_text_place_and_library() {
    let (c, _) = fixture();
    let record = |id: &str| c.records.iter().find(|r| r.id == id).unwrap();
    let wash = record("library/paintkit#pkwash");
    assert_eq!(wash.names, ["pkwash"]);
    assert_eq!(wash.resource, "library/paintkit");
    for part in ["watercolor wash", "Example: newpath", "/Bloom [0..1]"] {
        assert!(wash.text.contains(part), "{part}");
    }
    let at = wash.content.as_ref().unwrap();
    let file = c.contents.iter().find(|f| f.path == at.path).unwrap();
    let (first, last) = at.lines.unwrap();
    let lines: Vec<_> = file.text.as_ref().unwrap().lines().collect();
    assert!(lines[first as usize - 1].starts_with("% @kind"));
    assert!(lines[last as usize - 1].starts_with("/pkwash"));

    // graph.ps has no catalog entries, so its comments speak for it.
    let plot = record("library/graph#plotfn");
    let basis = plot.ext["derived_from"].as_str().unwrap();
    assert!(basis.contains("lib/graph.ps"));
    assert!(plot.text.contains("{x->y} plotfn"));
}

#[test]
fn edges_say_whether_the_source_declares_them() {
    let (c, _) = fixture();
    let edge = |from: &str, to: &str| {
        let found = c.edges.iter().find(|e| e.from == from && e.to == to);
        found.unwrap()
    };
    let declared = edge("library/paintkit", "library/artkit");
    assert_eq!(declared.origin, Origin::Declared);
    assert_eq!(declared.evidence, "lib/paintkit.ps:17 @requires");
    let inferred = edge("library/styles/toon", "library/artkit");
    assert_eq!(inferred.origin, Origin::Inferred);
    let example = edge("example/family_tree", "library/functional");
    assert_eq!(example.relation, Relation::ExampleOf);
}

#[test]
fn licences_and_minimum_versions_come_from_the_source() {
    let (c, _) = fixture();
    let code = "MIT OR Apache-2.0";
    let mixed = "CC0-1.0 AND (MIT OR Apache-2.0)";
    for (id, license, minimum) in [
        ("skill/functional-postscript", code, Some(">=0.7.0")),
        ("library/aspect", code, Some(">=0.7.0")),
        ("library/paintkit", code, Some(">=0.6.0")),
        // Both have an entry in the changelog, but none that says it was added.
        ("library/artkit", code, None),
        ("library/graph", code, None),
        // Examples need what the libraries they load need.
        ("example/family_tree", "CC0-1.0", Some(">=0.7.0")),
        ("example/hortus", mixed, None),
    ] {
        let r = c.resources.iter().find(|r| r.id == id).unwrap();
        assert_eq!(r.license.as_deref(), Some(license), "{id}");
        let requires: Vec<_> = r.requires.iter().map(|q| q.version.as_str()).collect();
        assert_eq!(requires, Vec::from_iter(minimum), "{id}");
        assert!(r.ext["requires_basis"].is_string(), "{id}");
        let unstated = "Taken from pscat 0.8.0. The source states no minimum version.";
        let says_so = r.usage.iter().any(|u| u == unstated);
        assert_eq!(says_so, minimum.is_none(), "{id}");
    }
}

#[test]
fn the_revision_and_version_are_checked() {
    let dir = tempfile::tempdir().unwrap();
    small_tree(dir.path());
    let error = |json: &str, revision: &str| {
        let result = read_at(dir.path(), json, revision);
        format!("{:#}", result.unwrap_err())
    };
    let old = r#"{"pscat_version":"0.7.1","capabilities":[]}"#;
    let mismatch = "\"0.8.0\" but the capabilities are from 0.7.1";
    assert!(error(old, REVISION).contains(mismatch));
    assert!(error(&capabilities(""), "v0.8.0").contains("full commit hash"));
    assert!(error("{", REVISION).contains("capabilities"));
    fs::remove_file(dir.path().join("licenses/assets.json")).unwrap();
    assert!(error(&capabilities(""), REVISION).contains("licenses/assets.json is missing"));
}

#[test]
fn gaps_in_the_source_stay_gaps() {
    let dir = tempfile::tempdir().unwrap();
    small_tree(dir.path());
    let source = "%!PS\n% @requires: (lib/gone.ps) run\n/dot { } def\n";
    write(dir.path(), "lib/glyphs.ps", source);
    write(dir.path(), "lib/bad.ps", "%!PS\n% \u{1b}[31mRed\n");
    write(dir.path(), "lib/latin.ps", b"% caf\xe9\n");
    let rows = r#"{"name":"dot","kind":"procedure","description":"Draws a dot.",
         "source":"lib/glyphs.ps","load":"(lib/gone.ps) run (lib/glyphs.ps) run"},
        {"name":"x","kind":"procedure","description":"X.","source":"lib/absent.ps"}"#;
    let (c, warnings) = read(dir.path(), &capabilities(rows));
    let ids: Vec<_> = c.resources.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["library/bad", "library/glyphs"]);
    assert_eq!(c.resources[1].license.as_deref(), Some("OFL-1.1"));
    assert!(c.resources[1].requires.is_empty());
    assert!(c.edges.is_empty());
    let all = warnings.join("\n");
    for part in [
        "CHANGELOG.md: not read",
        "lib/latin.ps: skipped, not UTF-8",
        "lib/absent.ps: in the catalog but not in the source",
        "no library/gone in the source, edge dropped (lib/glyphs.ps:2 @requires)",
    ] {
        assert!(all.contains(part), "{part} not in {all}");
    }
}

#[cfg(unix)]
#[test]
fn nothing_outside_the_tree_is_read() {
    use std::os::unix::fs::symlink;
    let outside = tempfile::tempdir().unwrap();
    write(outside.path(), "secret.ps", "% hunter2\n");
    let dir = tempfile::tempdir().unwrap();
    small_tree(dir.path());
    write(dir.path(), "lib/a.ps", "% A\n");
    let secret = outside.path().join("secret.ps");
    symlink(&secret, dir.path().join("lib/link.ps")).unwrap();
    symlink(outside.path(), dir.path().join("skills")).unwrap();
    let absolute = secret.display();
    let manifest = format!(
        r#"{{"pieces":[{{"id":"x","source":"gallery/../../../{absolute}"}},
            {{"id":"y","source":"{absolute}"}}]}}"#
    );
    write(dir.path(), "gallery/manifest.json", &manifest);
    let (c, warnings) = read(dir.path(), &capabilities(""));
    assert_eq!(c.resources.len(), 1);
    assert!(
        !serde_json::to_string(&c.contents)
            .unwrap()
            .contains("hunter2")
    );
    let count = |part: &str| warnings.iter().filter(|w| w.contains(part)).count();
    assert_eq!(count("symlinks are not followed"), 2);
    assert_eq!(count("does not exist"), 2);
}

/// Run with `NOSEWISE_PSCAT_SOURCE` (a pscat 0.8.0 tree) and
/// `NOSEWISE_PSCAT_CAPABILITIES` (its `pscat --capabilities` output).
#[test]
#[ignore = "needs a full pscat source tree"]
fn the_whole_release_imports() {
    let path = |name: &str| PathBuf::from(std::env::var_os(name).expect(name));
    let capabilities = fs::read_to_string(path("NOSEWISE_PSCAT_CAPABILITIES")).unwrap();
    let source = path("NOSEWISE_PSCAT_SOURCE");
    let (c, _) = read(&source, &capabilities);
    assert_eq!(
        output::outline(&c).unwrap(),
        output::outline(&read(&source, &capabilities).0).unwrap()
    );
    for r in &c.records {
        assert!(Size::of(&r.embedding_text()).fits(), "{} is too long", r.id);
    }
    // The ids in the evaluation set come from the source, not from here.
    let refs = fs::read_to_string(root().join("eval/refs/pscat.txt")).unwrap();
    let refs: BTreeSet<_> = refs.lines().map(str::to_owned).collect();
    let ids = c.resources.iter().map(|r| format!("pscat:{}", r.id));
    assert_eq!(ids.collect::<BTreeSet<_>>(), refs);
    let rows: serde_json::Value = serde_json::from_str(&capabilities).unwrap();
    let names: BTreeSet<_> = c.records.iter().flat_map(|r| &r.names).collect();
    for row in rows["capabilities"].as_array().unwrap() {
        let name = row["name"].as_str().unwrap().to_owned();
        assert!(names.contains(&name), "{name}");
    }
}
