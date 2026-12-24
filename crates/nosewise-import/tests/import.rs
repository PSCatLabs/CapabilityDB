use std::fs;
use std::path::{Path, PathBuf};

use nosewise_core::collection::{Collection, Content, ContentRef, Record, Resource};
use nosewise_import::files::{Limits, Tree};
use nosewise_import::text::Size;
use nosewise_import::{Provenance, Warnings, documents, output, skills};

fn fixture(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(path)
}

fn read(
    dir: &Path,
    limits: Limits,
    from: &Provenance,
    is_skills: bool,
) -> (Collection, Vec<String>) {
    let mut warnings = Warnings::default();
    let mut tree = Tree::open(dir, limits, &mut warnings).unwrap();
    let mut out = Collection {
        header: from.header("test", "Test"),
        ..Default::default()
    };
    if is_skills {
        skills::Importer::new("skill", None).import_all(&mut tree, from, &mut out, &mut warnings);
    } else {
        let options = documents::Options {
            kind: "document".into(),
            license: Some("MIT OR Apache-2.0".into()),
        };
        documents::import(&mut tree, from, &options, &mut out, &mut warnings);
    }
    output::tidy(&mut out, &mut warnings);
    out.validate().unwrap();
    (out, warnings.0)
}

fn markdown(dir: &Path) -> (Collection, Vec<String>) {
    read(dir, Limits::default(), &Provenance::default(), false)
}

fn skill(dir: &Path) -> (Collection, Vec<String>) {
    read(dir, Limits::default(), &Provenance::default(), true)
}

/// Set `UPDATE_GOLDEN=1` to rewrite the files after a deliberate change.
fn golden(name: &str, collection: &Collection) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(name);
    let got = output::outline(collection).unwrap();
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        fs::write(&path, &got).unwrap();
    }
    let want = fs::read_to_string(&path).unwrap();
    for (got, want) in got.lines().zip(want.lines()) {
        assert_eq!(got, want);
    }
    assert_eq!(got.lines().count(), want.lines().count());
}

/// Every record is small enough, and is made of the lines it points to.
fn check_records(c: &Collection) {
    for r in &c.records {
        assert!(Size::of(&r.embedding_text()).fits(), "{} is too long", r.id);
        let Some(at) = &r.content else { continue };
        let (first, last) = at.lines.unwrap();
        let file = c
            .contents
            .iter()
            .find(|f| f.resource == r.resource && f.path == at.path)
            .unwrap();
        let lines: Vec<&str> = file.text.as_ref().unwrap().lines().collect();
        assert!(last as usize <= lines.len(), "{}: {last}", r.id);
        let mut rest = lines[first as usize - 1..last as usize]
            .iter()
            .flat_map(|l| l.chars());
        for c in r.text.chars().filter(|c| !c.is_whitespace()) {
            assert!(
                rest.any(|x| x == c),
                "{}: not in lines {first}-{last}",
                r.id
            );
        }
    }
}

fn write(dir: &Path, path: &str, text: impl AsRef<[u8]>) {
    let path = dir.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

#[test]
fn markdown_fixture() {
    let from = Provenance {
        url: Some("https://github.com/rust-lang/api-guidelines".into()),
        revision: Some("97a0969cb07fe4cabb0eed8a56234053f47d83dc".into()),
        base: "src".into(),
    };
    let dir = fixture("rust-api-guidelines/src");
    let (c, warnings) = read(&dir, Limits::default(), &from, false);
    assert!(warnings.is_empty(), "{warnings:?}");
    check_records(&c);
    golden("rust-api-guidelines.txt", &c);
    let (again, _) = read(&dir, Limits::default(), &from, false);
    assert_eq!(
        output::outline(&c).unwrap(),
        output::outline(&again).unwrap()
    );
}

#[test]
fn skills_fixture() {
    let from = Provenance {
        url: Some("https://github.com/anthropics/skills".into()),
        revision: Some("719bc4d770751e89b8937629f83a2f87bcdef070".into()),
        base: "skills".into(),
    };
    let (c, warnings) = read(
        &fixture("anthropic-skills/skills"),
        Limits::default(),
        &from,
        true,
    );
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    check_records(&c);
    golden("anthropic-skills.txt", &c);
    // "Complete terms in LICENSE.txt" is kept, but is not a licence we can name.
    assert!(c.resources.iter().all(|r| r.license.is_none()));
    assert_eq!(
        c.resources[0].ext["frontmatter"]["license"],
        "Complete terms in LICENSE.txt"
    );
}

#[test]
fn a_skill_keeps_what_it_states_and_all_its_files() {
    let dir = tempfile::tempdir().unwrap();
    let main = "---\nname: bake\ndescription: Bake bread.\nlicense: MIT\ncompatibility: an oven\n\
                metadata:\n  version: \"1.10\"\n---\n# Bake\nMix, prove and bake.\n";
    write(dir.path(), "bake/SKILL.md", main);
    write(
        dir.path(),
        "bake/references/rye.md",
        "# Rye\n## Sour\nFeed the starter.\n",
    );
    write(dir.path(), "bake/LICENSE.md", "# Licence\nAll of it.\n");
    write(dir.path(), "bake/scripts/run.sh", "exit 1\n");
    write(dir.path(), "bake/loaf.png", [0x89, b'P', 0, 0xff]);
    write(
        dir.path(),
        "bake/nested/SKILL.md",
        "---\nname: nested\ndescription: x\n---\ny\n",
    );
    write(dir.path(), "bake/nested/a.md", "z\n");

    let (c, warnings) = skill(dir.path());
    let bake = c.resources.iter().find(|r| r.id == "skill/bake").unwrap();
    assert_eq!(bake.license.as_deref(), Some("MIT"));
    assert_eq!(bake.version.as_deref(), Some("1.10"));
    assert_eq!(bake.ext["frontmatter"]["compatibility"], "an oven");
    assert_eq!(bake.ext["omitted_files"][0], "loaf.png");
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("loaf.png") && w.contains("only be stored by its URL"))
    );
    let mut files: Vec<_> = c
        .contents
        .iter()
        .filter(|f| f.resource == "skill/bake")
        .map(|f| f.path.as_str())
        .collect();
    files.sort_unstable();
    assert_eq!(
        files,
        [
            "LICENSE.md",
            "SKILL.md",
            "references/rye.md",
            "scripts/run.sh"
        ]
    );
    let rye = c
        .records
        .iter()
        .find(|r| r.text.contains("starter"))
        .unwrap();
    assert_eq!(rye.title, "bake > Rye > Sour");
    assert_eq!(rye.content.as_ref().unwrap().path, "references/rye.md");
    assert!(!c.records.iter().any(|r| r.text.contains("All of it")));

    let from = Provenance {
        url: Some("https://github.com/o/r".into()),
        ..Default::default()
    };
    let (c, _) = read(dir.path(), Limits::default(), &from, true);
    let image = c.contents.iter().find(|f| f.path == "loaf.png").unwrap();
    assert_eq!((image.bytes, image.text.is_none()), (4, true));
    assert_eq!(
        image.url.as_deref(),
        Some("https://github.com/o/r/raw/HEAD/bake/loaf.png")
    );
}

#[test]
fn broken_frontmatter_is_reported_and_the_skill_kept() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "a/SKILL.md",
        "---\nname: a\ndescription: Use when: x\n---\nHow to a.\n",
    );
    write(dir.path(), "b/SKILL.md", "Just text about b.\n");
    write(
        dir.path(),
        "c/SKILL.md",
        "---\nname: ../../etc\ndescription: x\n---\nc\n",
    );
    write(dir.path(), "d/SKILL.md", b"---\nname: d\n---\n\xff\xfe\n");
    let (c, warnings) = skill(dir.path());
    let ids: Vec<_> = c.resources.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["skill/a", "skill/b", "skill/c"]);
    assert_eq!(c.resources[0].summary, "How to a.");
    let all = warnings.join("\n");
    for part in [
        "a/SKILL.md: frontmatter ignored",
        "b/SKILL.md: no front",
        "not a valid skill name",
        "d/SKILL.md: skipped, not UTF-8",
    ] {
        assert!(all.contains(part), "{part} not in {all}");
    }
}

#[test]
fn bad_files_are_reported_and_left_out() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "good.md", "# Good\nText.\n");
    write(dir.path(), "bad.md", b"# Bad\n\xc3\x28\n");
    write(dir.path(), "huge.md", "a ".repeat(3000));
    write(dir.path(), "long.md", "a ".repeat(2000));
    write(dir.path(), "empty.md", "");
    write(dir.path(), "a:b.md", "# Colon\ntext\n");
    write(dir.path(), ".hidden/x.md", "# Hidden\ntext\n");
    write(dir.path(), ".git/x.md", "# Git\ntext\n");
    write(dir.path(), "1/2/3/deep.md", "# Deep\ntext\n");
    let limits = Limits {
        file_bytes: 5000,
        text_bytes: 3000,
        depth: 3,
        ..Default::default()
    };
    let (c, warnings) = read(dir.path(), limits, &Provenance::default(), false);
    let ids: Vec<_> = c.resources.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["good"]);
    let all = warnings.join("\n");
    for part in [
        "bad.md: skipped, not UTF-8",
        "huge.md: skipped, larger",
        "long.md: skipped, not UTF-8 text of at most 3000",
        "empty.md: skipped",
        "a:b.md",
        "1/2/3: skipped, too many nested",
    ] {
        assert!(all.contains(part), "{part} not in {all}");
    }
    assert!(!all.contains("hidden") && !all.contains(".git"));
}

#[test]
fn likely_secrets_are_left_out() {
    let dir = tempfile::tempdir().unwrap();
    let main = "---\nname: s\ndescription: x\n---\nbody\n";
    write(dir.path(), "s/SKILL.md", main);
    for name in [
        ".env",
        ".env.local",
        "prod.env",
        "server.pem",
        "id_rsa",
        ".npmrc",
    ] {
        write(dir.path(), &format!("s/{name}"), "TOKEN=hunter2");
    }
    // Put together here, so that this file does not look like a key itself.
    let header = format!("-----BEGIN {} KEY-----", "PRIVATE");
    let key = format!("{header}\n{}\n", "QUJD".repeat(16));
    write(dir.path(), "s/notes.md", format!("# Notes\n{key}"));
    write(
        dir.path(),
        "s/pem.md",
        format!("# PEM\nIt starts with `{header}`.\n"),
    );
    let (c, warnings) = skill(dir.path());
    let files: Vec<_> = c.contents.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(files, ["SKILL.md", "pem.md"]);
    assert_eq!(c.resources[0].ext["omitted_files"][0], "notes.md");
    assert_eq!(warnings.len(), 7, "{warnings:?}");
    let all = serde_json::to_string(&c.records).unwrap() + &warnings.join("\n");
    assert!(!all.contains("hunter2") && !all.contains("QUJD"));
}

/// A warning names the file, and only control characters are refused in names.
#[cfg(unix)]
#[test]
fn warnings_cannot_reorder_a_line() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "a.md", "# A\nbody\n");
    std::os::unix::fs::symlink("a.md", dir.path().join("l\u{202e}k.md")).unwrap();
    let mut program = std::process::Command::new(env!("CARGO_BIN_EXE_nosewise-import"));
    program.args(["markdown", "--id", "x"]).arg(dir.path());
    let shown = String::from_utf8(program.output().unwrap().stderr).unwrap();
    assert!(shown.contains("l\u{fffd}k.md: skipped"), "{shown:?}");
}

#[test]
fn large_text_is_named_by_hash_and_url() {
    let dir = tempfile::tempdir().unwrap();
    let main = "---\nname: s\ndescription: x\n---\nbody\n";
    write(dir.path(), "s/SKILL.md", main);
    write(dir.path(), "s/big.csv", "1,2\n".repeat(600_000));
    let from = Provenance {
        url: Some("https://github.com/o/r".into()),
        ..Default::default()
    };
    let (c, warnings) = read(dir.path(), Limits::default(), &from, true);
    assert!(warnings.is_empty(), "{warnings:?}");
    let big = c.contents.iter().find(|f| f.path == "big.csv").unwrap();
    assert_eq!((big.bytes, big.text.is_none()), (2_400_000, true));
    assert_eq!(big.media_type, "text/csv");
}

#[test]
fn odd_values_are_made_to_fit_the_format() {
    let label = |s: &str| s.repeat(2000);
    let content = |path: &str| Content::from_text("a", path, "text/plain", "x".into());
    let record = |id: &str, path: &str| Record {
        id: id.into(),
        resource: "a".into(),
        role: "section".into(),
        title: "two\nlines\u{1b}[31m".into(),
        text: "bell\u{7}\r\nnext".into(),
        names: (0..300).map(|i| format!("n{i}")).collect(),
        content: Some(ContentRef {
            path: path.into(),
            lines: None,
        }),
        ..Default::default()
    };
    let mut c = Collection {
        header: Provenance::default().header("test", "Test"),
        resources: vec![Resource {
            id: "a".into(),
            kind: "document".into(),
            title: label("é"),
            version: Some("\u{1}".into()),
            ext: [
                (
                    "long".to_owned(),
                    label("0123456789012345678901234567890123456789").into(),
                ),
                ("short".to_owned(), "x".into()),
            ]
            .into(),
            ..Default::default()
        }],
        records: vec![record("1", "Readme.md"), record("2", "README.md")],
        contents: ["Readme.md", "README.md", "b/c", "B", "d", "D/e"]
            .map(content)
            .into(),
        ..Default::default()
    };
    let mut warnings = Warnings::default();
    output::tidy(&mut c, &mut warnings);
    c.validate().unwrap();
    assert_eq!(c.resources[0].version, None);
    assert_eq!(c.resources[0].ext.len(), 1);
    assert_eq!(c.records.len(), 1);
    assert_eq!(c.records[0].title, "two lines[31m");
    assert_eq!(c.records[0].text, "bell\nnext");
    let paths: Vec<_> = c.contents.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["Readme.md", "b/c", "d"]);
    assert_eq!(warnings.0.len(), 6, "{warnings:?}");
}

#[test]
fn limits_on_entries_and_total_size_hold() {
    let dir = tempfile::tempdir().unwrap();
    for i in 0..20 {
        write(dir.path(), &format!("{i:02}/x.md"), "# T\nsome text\n");
    }
    let few = Limits {
        entries: 10,
        ..Default::default()
    };
    let (c, warnings) = read(dir.path(), few, &Provenance::default(), false);
    assert_eq!((c.resources.len(), warnings.len()), (5, 1), "{warnings:?}");
    let small = Limits {
        total_bytes: 30,
        ..Default::default()
    };
    let (c, warnings) = read(dir.path(), small, &Provenance::default(), false);
    assert_eq!((c.resources.len(), warnings.len()), (2, 18));
}

#[cfg(unix)]
#[test]
fn symlinks_are_reported_not_followed() {
    use std::os::unix::fs::symlink;
    let outside = tempfile::tempdir().unwrap();
    write(outside.path(), "secret.md", "# Secret\ntoken\n");
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "s/SKILL.md",
        "---\nname: s\ndescription: x\n---\nbody\n",
    );
    symlink(
        outside.path().join("secret.md"),
        dir.path().join("s/file.md"),
    )
    .unwrap();
    symlink(outside.path(), dir.path().join("s/folder")).unwrap();
    symlink("../..", dir.path().join("s/loop")).unwrap();
    let (c, warnings) = skill(dir.path());
    assert_eq!(c.contents.len(), 1);
    assert_eq!(warnings.len(), 3);
    assert!(
        warnings
            .iter()
            .all(|w| w.contains("symlinks are not followed"))
    );
    // The folder given by the user may itself be a link.
    let link = outside.path().join("link");
    symlink(dir.path(), &link).unwrap();
    assert_eq!(skill(&link).0.resources.len(), 1);
}

#[test]
fn hostile_markdown_stays_within_limits() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "quotes.md", ">".repeat(20_000) + " deep");
    write(dir.path(), "brackets.md", "[".repeat(50_000) + "x");
    write(
        dir.path(),
        "word.md",
        format!("# {}\n{}", "t".repeat(3000), "x".repeat(100_000)),
    );
    write(dir.path(), "same.md", "# a\nb\n".repeat(50_000));
    write(
        dir.path(),
        "comments.md",
        "<!-- x -->\n\n".repeat(50_000) + "end",
    );
    let (c, warnings) = markdown(dir.path());
    assert_eq!(c.resources.len(), 5, "{warnings:?}");
    for r in &c.records {
        assert!(Size::of(&r.text).fits(), "{}", r.id);
    }
}
