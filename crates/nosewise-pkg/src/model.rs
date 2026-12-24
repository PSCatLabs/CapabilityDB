//! The documents: manifest, release, index and lockfile. All may come from
//! strangers, so reading one checks every rule. See `docs/packages.md`.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt;
use std::str::FromStr;

use semver::{Version, VersionReq};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::{Error, Result};

pub const PACKAGE_FORMAT: &str = "nosewise-package/1";
pub const RELEASE_FORMAT: &str = "nosewise-release/1";
pub const INDEX_FORMAT: &str = "nosewise-index/1";
pub const LOCK_FORMAT: &str = "nosewise-lock/1";

pub const MAX_MANIFEST_BYTES: u64 = 256 * 1024;
pub const MAX_RELEASE_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_INDEX_BYTES: u64 = 1024 * 1024;
pub const MAX_LOCK_BYTES: u64 = 1024 * 1024;
pub const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_PACKAGE_BYTES: u64 = 256 * 1024 * 1024;
pub const MAX_FILES: usize = 4096;
/// Most releases in one index.
pub const MAX_RELEASES: usize = 2000;
/// Most dependencies, and most files wanted from the runtime.
pub const MAX_ITEMS: usize = 256;
/// Most packages in one environment.
pub const MAX_PACKAGES: usize = 500;
pub const MAX_PATH_BYTES: usize = 200;
const MAX_TEXT_BYTES: usize = 1024;

/// `namespace/name`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Name(String);

impl Name {
    /// `namespace-name`. Unique, because a namespace has no `-`.
    pub fn folder(&self) -> String {
        self.0.replacen('/', "-", 1)
    }
}

impl FromStr for Name {
    type Err = Error;
    fn from_str(s: &str) -> Result<Self> {
        let part = |p: &str, dash: bool| {
            (1..=64).contains(&p.len())
                && p.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || (dash && b == b'-'))
                && !p.starts_with('-')
                && !p.ends_with('-')
                && !is_device(p)
        };
        match s.split_once('/') {
            Some((space, name)) if part(space, false) && part(name, true) => Ok(Name(s.into())),
            _ => Err(Error::Invalid(format!(
                "{} is not a package name: write namespace/name in a-z and 0-9, \
                 with - only inside the second part",
                show(s)
            ))),
        }
    }
}

impl TryFrom<String> for Name {
    type Error = Error;
    fn try_from(s: String) -> Result<Self> {
        s.parse()
    }
}

impl From<Name> for String {
    fn from(n: Name) -> String {
        n.0
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A SHA-256 in lower-case hex.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Digest(String);

impl Digest {
    pub fn of(bytes: &[u8]) -> Self {
        Self::finish(Sha256::new_with_prefix(bytes))
    }

    pub(crate) fn finish(hash: Sha256) -> Self {
        Digest(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Digest {
    type Error = Error;
    fn try_from(s: String) -> Result<Self> {
        let hex = |b: u8| matches!(b, b'0'..=b'9' | b'a'..=b'f');
        if s.len() == 64 && s.bytes().all(hex) {
            Ok(Digest(s))
        } else {
            Err(Error::Invalid(format!("{} is not a SHA-256", show(&s))))
        }
    }
}

impl From<Digest> for String {
    fn from(d: Digest) -> String {
        d.0
    }
}

impl fmt::Display for Digest {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// `package.toml`: what the author states.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// Always [`PACKAGE_FORMAT`].
    pub format: String,
    pub name: Name,
    pub version: Version,
    /// An SPDX expression, by convention: only its length and characters are checked.
    pub license: String,
    pub summary: String,
    /// The file that loads the package.
    pub entry: String,
    /// Files built into the runtime that have to be loaded first, in load order.
    #[serde(default)]
    pub provided: Vec<String>,
    /// The one runtime the package is for, and the versions of it that work.
    pub runtime: BTreeMap<String, VersionReq>,
    #[serde(default)]
    pub dependencies: BTreeMap<Name, VersionReq>,
}

/// One published version. The hash of its bytes identifies it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Release {
    /// Always [`RELEASE_FORMAT`].
    pub format: String,
    pub package: Manifest,
    /// Sorted by path.
    pub files: Vec<FileEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileEntry {
    pub path: String,
    pub size: u64,
    pub sha256: Digest,
}

/// The releases of one package in a registry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Index {
    /// Always [`INDEX_FORMAT`].
    pub format: String,
    pub name: Name,
    pub releases: Vec<Listed>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Listed {
    pub version: Version,
    /// Of the release document.
    pub sha256: Digest,
}

/// Exactly what an environment holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lock {
    /// Always [`LOCK_FORMAT`].
    pub format: String,
    /// As the user gave it: a folder or an address.
    pub registry: String,
    /// What the versions were chosen for.
    pub runtime: LockedRuntime,
    pub requested: BTreeMap<Name, VersionReq>,
    /// In load order.
    pub packages: Vec<Locked>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LockedRuntime {
    pub name: String,
    pub version: Version,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Locked {
    pub name: Name,
    pub version: Version,
    /// Of the release document.
    pub sha256: Digest,
}

impl Manifest {
    pub fn read(text: &str) -> Result<Self> {
        let manifest: Self =
            toml::from_str(text).map_err(|e| Error::Invalid(clean(&e.to_string())))?;
        manifest.validate()?;
        Ok(manifest)
    }

    fn validate(&self) -> Result<()> {
        format_is(&self.format, PACKAGE_FORMAT)?;
        plain_version(&self.version)?;
        line("license", &self.license)?;
        line("summary", &self.summary)?;
        check_path(&self.entry)?;
        check(self.runtime.len() == 1, || {
            "[runtime] has to name exactly one runtime".into()
        })?;
        self.runtime
            .keys()
            .try_for_each(|name| line("runtime name", name))?;
        let provided = &self.provided;
        at_most("provided files", provided.len(), MAX_ITEMS)?;
        provided.iter().try_for_each(|p| check_path(p))?;
        check(
            provided.iter().collect::<HashSet<_>>().len() == provided.len(),
            || "a provided file is listed twice".into(),
        )?;
        at_most("dependencies", self.dependencies.len(), MAX_ITEMS)?;
        check(!self.dependencies.contains_key(&self.name), || {
            format!("{} depends on itself", self.name)
        })
    }
}

impl Release {
    pub fn read(bytes: &[u8]) -> Result<Self> {
        let release: Self = json(bytes)?;
        release.validate()?;
        Ok(release)
    }

    pub fn validate(&self) -> Result<()> {
        format_is(&self.format, RELEASE_FORMAT)?;
        self.package.validate()?;
        at_most("files", self.files.len(), MAX_FILES)?;
        for f in &self.files {
            check_path(&f.path)?;
            check(f.size <= MAX_FILE_BYTES, || {
                format!("{} is over {MAX_FILE_BYTES} bytes", f.path)
            })?;
        }
        check(self.size() <= MAX_PACKAGE_BYTES, || {
            format!("the files are over {MAX_PACKAGE_BYTES} bytes together")
        })?;
        no_clashes(self.files.iter().map(|f| f.path.as_str()))?;
        let entry = &self.package.entry;
        check(self.files.iter().any(|f| f.path == *entry), || {
            format!("the entry {entry} is not among the files")
        })
    }

    pub fn size(&self) -> u64 {
        self.files
            .iter()
            .fold(0, |sum, f| sum.saturating_add(f.size))
    }

    /// `namespace/name version`.
    pub fn label(&self) -> String {
        format!("{} {}", self.package.name, self.package.version)
    }
}

impl Index {
    pub fn read(bytes: &[u8]) -> Result<Self> {
        let index: Self = json(bytes)?;
        format_is(&index.format, INDEX_FORMAT)?;
        at_most("releases", index.releases.len(), MAX_RELEASES)?;
        let mut seen = HashSet::new();
        for r in &index.releases {
            plain_version(&r.version)?;
            check(seen.insert(&r.version), || {
                format!("{} {} is listed twice", index.name, r.version)
            })?;
        }
        Ok(index)
    }
}

impl Lock {
    pub fn read(bytes: &[u8]) -> Result<Self> {
        let lock: Self = json(bytes)?;
        format_is(&lock.format, LOCK_FORMAT)?;
        line("registry", &lock.registry)?;
        line("runtime name", &lock.runtime.name)?;
        at_most("packages", lock.packages.len(), MAX_PACKAGES)?;
        let mut seen = HashSet::new();
        for p in &lock.packages {
            check(seen.insert(&p.name), || {
                format!("{} is locked twice", p.name)
            })?;
        }
        Ok(lock)
    }
}

fn json<T: DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    serde_json::from_slice(bytes).map_err(|e| Error::Invalid(clean(&e.to_string())))
}

pub(crate) fn to_json(value: &impl Serialize) -> Vec<u8> {
    let mut bytes = serde_json::to_vec_pretty(value).expect("documents have string keys");
    bytes.push(b'\n');
    bytes
}

pub(crate) fn check(ok: bool, message: impl FnOnce() -> String) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(Error::Invalid(message()))
    }
}

fn at_most(what: &str, count: usize, limit: usize) -> Result<()> {
    check(count <= limit, || format!("over {limit} {what}"))
}

fn format_is(found: &str, expected: &str) -> Result<()> {
    check(found == expected, || {
        format!(
            "format is {}, but this tool reads {expected:?}",
            show(found)
        )
    })
}

/// Versions that differ only in build metadata have no order.
fn plain_version(v: &Version) -> Result<()> {
    check(v.build.is_empty(), || {
        format!("version {v}: leave out the build metadata after +")
    })
}

/// One line that says something.
fn line(field: &str, s: &str) -> Result<()> {
    check(!s.trim().is_empty(), || format!("{field} is empty"))?;
    check(s.len() <= MAX_TEXT_BYTES, || {
        format!("{field} is over {MAX_TEXT_BYTES} bytes")
    })?;
    check(!s.chars().any(char::is_control), || {
        format!("{field} has a control character or line break")
    })
}

/// Text of an error that may quote a stranger's document. Line breaks stay.
fn clean(s: &str) -> String {
    let s = nosewise_core::collection::clean_text(s);
    match s.char_indices().nth(500) {
        Some((i, _)) => format!("{}...", &s[..i]),
        None => s.trim_end().to_owned(),
    }
}

/// Quoted, escaped and cut.
pub(crate) fn show(s: &str) -> String {
    format!("{:?}", clean(s))
}

/// A relative path that means the same on every system, and needs no quoting
/// in a shell or a program. ASCII, because some file systems treat different
/// spellings of one accented letter as the same name.
pub fn check_path(path: &str) -> Result<()> {
    let part = |p: &str| {
        !p.is_empty()
            && !p.starts_with('.')
            && !p.ends_with('.')
            && !is_device(p)
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-+@".contains(&b))
    };
    check(
        path.len() <= MAX_PATH_BYTES && path.split('/').all(part),
        || {
            format!(
                "{} cannot be a path in a package: use a relative path of up to {MAX_PATH_BYTES} \
                 letters, digits and . _ - + @, with / between folders, no part that starts \
                 or ends with a dot, and no name that Windows reserves",
                show(path)
            )
        },
    )
}

/// Names such as `nul.txt` open a device on Windows.
fn is_device(part: &str) -> bool {
    let stem = part.split('.').next().unwrap_or(part).to_ascii_lowercase();
    match stem.as_str() {
        "con" | "prn" | "aux" | "nul" => true,
        s => s
            .strip_prefix("com")
            .or(s.strip_prefix("lpt"))
            .is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit()),
    }
}

/// Refuses paths that cannot all exist on a disk that ignores case.
pub(crate) fn no_clashes<'a>(paths: impl Iterator<Item = &'a str>) -> Result<()> {
    let mut files = BTreeSet::new();
    for p in paths {
        check(files.insert(p.to_ascii_lowercase()), || {
            format!("{p} is there twice, ignoring case")
        })?;
    }
    for p in &files {
        for (i, _) in p.match_indices('/') {
            check(!files.contains(&p[..i]), || {
                format!("{} is both a file and a folder", &p[..i])
            })?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = r#"
format = "nosewise-package/1"
name = "acme/wash"
version = "1.0.0"
license = "MIT"
summary = "Washes."
entry = "main.x"
provided = ["lib/base.x"]
[runtime]
node = ">=1"
[dependencies]
"acme/paper" = "^1.2"
"#;

    fn release(files: &[&str]) -> Release {
        Release {
            format: RELEASE_FORMAT.into(),
            package: Manifest::read(MANIFEST).unwrap(),
            files: files
                .iter()
                .map(|p| FileEntry {
                    path: (*p).into(),
                    size: 1,
                    sha256: Digest::of(b"x"),
                })
                .collect(),
        }
    }

    #[test]
    fn a_release_round_trips() {
        let r = release(&["main.x", "part/a.x"]);
        assert_eq!(Release::read(&to_json(&r)).unwrap(), r);
        assert_eq!(r.package.name.folder(), "acme-wash");
    }

    #[test]
    fn names_have_one_folder_each() {
        for good in ["acme/wash", "a1/b-c", "3d/2d"] {
            good.parse::<Name>().unwrap();
        }
        for bad in [
            "wash",
            "a-b/c",
            "acme/",
            "/x",
            "a/b/c",
            "Acme/x",
            "a/..",
            "a/-b",
            "a/b-",
            "con/x",
            "a/nul",
            "a/b.c",
            "a/\u{430}",
            "",
        ] {
            assert!(bad.parse::<Name>().is_err(), "{bad}");
        }
    }

    #[test]
    fn paths_stay_inside_on_every_system() {
        for good in ["main.x", "a/b/c-1.2_x@+.y", "console.x", "com10"] {
            check_path(good).unwrap();
        }
        let long = "a".repeat(MAX_PATH_BYTES + 1);
        for bad in [
            "",
            "/a",
            "a/",
            "a//b",
            "../a",
            "a/../b",
            "./a",
            "a\\b",
            "C:/a",
            "c:a",
            "a\nb",
            "a\u{1b}",
            "a b",
            "a)b",
            "caf\u{e9}",
            ".env",
            "a/.git/b",
            "a.",
            "NUL",
            "a/con.x",
            "Lpt1.txt",
            &long,
        ] {
            assert!(check_path(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn clashing_and_escaping_files_are_refused() {
        for (files, expect) in [
            (vec!["main.x", "a.x", "A.x"], "twice"),
            (vec!["main.x", "a", "A/b"], "both a file and a folder"),
            (
                vec!["main.x", "a", "a-b", "a/b"],
                "both a file and a folder",
            ),
            (vec!["main.x", "../x"], "cannot be a path"),
            (vec!["main.x", "/etc/x"], "cannot be a path"),
            (vec!["a.x"], "entry"),
        ] {
            let e = release(&files).validate().unwrap_err().to_string();
            assert!(e.contains(expect), "{files:?}: {e}");
        }
    }

    #[test]
    fn sizes_and_counts_are_limited() {
        let mut r = release(&["main.x"]);
        r.files[0].size = MAX_FILE_BYTES + 1;
        assert!(r.validate().is_err());

        let paths: Vec<_> = (0..5).map(|i| format!("f{i}")).collect();
        let mut r = release(&["main.x"]);
        r.files.extend(paths.iter().map(|p| FileEntry {
            path: p.clone(),
            size: MAX_FILE_BYTES,
            sha256: Digest::of(b""),
        }));
        assert!(r.validate().unwrap_err().to_string().contains("together"));

        let paths: Vec<_> = (0..=MAX_FILES).map(|i| format!("f{i}")).collect();
        let r = release(&paths.iter().map(String::as_str).collect::<Vec<_>>());
        assert!(r.validate().unwrap_err().to_string().contains("over"));
    }

    #[test]
    fn a_manifest_says_what_is_wrong() {
        for (from, to, expect) in [
            (
                "nosewise-package/1",
                "nosewise-package/2",
                "this tool reads",
            ),
            ("acme/wash", "wash", "namespace/name"),
            ("1.0.0", "1.0", "version"),
            ("1.0.0", "1.0.0+x", "build metadata"),
            ("Washes.", "a\\u001bb", "control"),
            ("acme/paper", "acme/wash", "itself"),
            ("lib/base.x", "../base.x", "relative"),
            ("license", "licence", "licence"),
            ("node = ", "deno = \">=1\"\nnode = ", "exactly one"),
            ("node = \">=1\"", "", "exactly one"),
        ] {
            let e = Manifest::read(&MANIFEST.replacen(from, to, 1)).unwrap_err();
            assert!(e.to_string().contains(expect), "{to}: {e}");
        }
    }

    #[test]
    fn an_index_lists_a_version_once() {
        let listed = |v: &str| Listed {
            version: v.parse().unwrap(),
            sha256: Digest::of(v.as_bytes()),
        };
        let mut index = Index {
            format: INDEX_FORMAT.into(),
            name: "acme/wash".parse().unwrap(),
            releases: vec![listed("1.0.0"), listed("1.1.0")],
        };
        Index::read(&to_json(&index)).unwrap();
        index.releases.push(listed("1.0.0"));
        assert!(Index::read(&to_json(&index)).is_err());
    }

    #[test]
    fn errors_cannot_drive_a_terminal() {
        let e = Release::read(b"{\"\\u001b[2J\":1}").unwrap_err();
        assert!(!e.to_string().contains('\u{1b}'), "{e}");
    }
}
