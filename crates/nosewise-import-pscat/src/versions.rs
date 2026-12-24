//! The lowest pscat version a resource needs, where the source states one.

use std::collections::HashMap;

use nosewise_core::collection::Requirement;
use semver::Version;

use crate::postscript::run_calls;

pub const CHANGELOG: &str = "CHANGELOG.md";

/// Libraries have no version of their own: they ship inside a release. A search
/// hides what a requirement excludes, so only a stated minimum becomes one: by
/// a skill, by a changelog entry that introduces the library, or by either for
/// a library that this one loads. No upper bound is stated anywhere.
#[derive(Debug)]
pub struct Versions {
    release: Version,
    /// Entries of the changelog: release, line and text.
    changes: Vec<(Version, usize, String)>,
    /// Resource id to its minimum, and what says so.
    stated: HashMap<String, (Version, String)>,
}

impl Versions {
    pub fn new(release: Version) -> Self {
        Versions {
            release,
            changes: Vec::new(),
            stated: HashMap::new(),
        }
    }

    /// Looks for "compiled into `pscat` 0.7.0 and later" in a skill. It holds
    /// for the skill and for the libraries loaded in the same paragraph.
    pub fn read_skill(&mut self, id: &str, file: &str, text: &str) {
        let mut line = 1;
        for paragraph in text.split("\n\n") {
            if let Some((_, rest)) = paragraph.split_once("compiled into `pscat` ")
                && let Some((version, _)) = rest.split_once(" and later")
                && let Ok(version) = Version::parse(version)
                && version <= self.release
            {
                let libraries = run_calls(paragraph)
                    .into_iter()
                    .filter_map(|f| crate::library_id(&f));
                for id in libraries.chain([id.to_owned()]) {
                    let basis = format!("{file}:{line}: in pscat {version} and later.");
                    self.stated.insert(id, (version.clone(), basis));
                }
            }
            line += paragraph.matches('\n').count() + 2;
        }
    }

    /// Reads `## [0.7.0] - date` headings and the `- ` entries under them.
    pub fn read_changelog(&mut self, text: &str) {
        let mut release = None;
        for (n, line) in (1..).zip(text.lines()) {
            if let Some(heading) = line.strip_prefix("## ") {
                let version = heading.trim_start_matches('[').split([']', ' ']).next();
                release = version.and_then(|v| Version::parse(v).ok());
            } else if let (Some(entry), Some(release)) = (line.strip_prefix("- "), &release)
                && *release <= self.release
            {
                self.changes.push((release.clone(), n, entry.to_owned()));
            }
        }
    }

    /// Looks for the changelog entry that introduces a library.
    pub fn read_library(&mut self, id: &str, file: &str, names: &[&str]) {
        let entries = self.changes.iter();
        let first = entries
            .filter(|(_, _, entry)| introduces(entry, file, names))
            .min_by(|a, b| a.0.cmp(&b.0));
        if let Some((version, line, _)) = first
            && !self.stated.contains_key(id)
        {
            let basis = format!(
                "{CHANGELOG}:{line}: introduced in pscat {version}. Parts of it may be newer."
            );
            self.stated.insert(id.to_owned(), (version.clone(), basis));
        }
    }

    /// A resource also needs what the libraries it loads need.
    pub fn inherit(&mut self, id: &str, loads: &[String]) {
        for other in loads {
            let Some((version, basis)) = self.stated.get(other) else {
                continue;
            };
            if self.stated.get(id).is_none_or(|(own, _)| version > own) {
                let basis = format!("It loads {other}. {basis}");
                self.stated.insert(id.to_owned(), (version.clone(), basis));
            }
        }
    }

    /// The minimum of a resource if one is stated, and what that rests on.
    pub fn of(&self, id: &str) -> (Option<Requirement>, String) {
        let release = &self.release;
        match self.stated.get(id) {
            Some((version, basis)) => {
                let requirement = Requirement {
                    runtime: "pscat".into(),
                    version: format!(">={version}"),
                };
                (Some(requirement), basis.clone())
            }
            None => {
                let basis = format!(
                    "Taken from pscat {release}. No minimum is stated by a skill, by a changelog \
                     entry that introduces it, or for a library it loads."
                );
                (None, basis)
            }
        }
    }
}

/// Whether a changelog entry says that a library was added. Naming it is not
/// enough, since most entries are about a change to it. These count:
///
/// - `Add lib/x.ps: ...`, `Add ... (x)`, but not `Add ... to x`
/// - `... a new x library`
/// - `What it does: lib/x.ps ...`, or a `library` with two of its public names
///   there. One name could be an ordinary word, and one word before the colon
///   is the area of a change.
fn introduces(entry: &str, file: &str, names: &[&str]) -> bool {
    let own = file.rsplit('/').next().unwrap_or(file);
    let stem = own.trim_end_matches(".ps");
    if entry.contains(&format!(" new {stem} library")) {
        return true;
    }
    if let Some(added) = entry.strip_prefix("Add ") {
        let what = added.split(" to ").next().unwrap_or(added);
        return what.contains(file) || what.contains(&format!("({stem})"));
    }
    let Some((topic, item)) = entry.split_once(": ") else {
        return false;
    };
    let item = item.split(", ").next().unwrap_or(item);
    let word = |c: char| c.is_alphanumeric() || c == '-' || c == '_';
    let words: Vec<&str> = item.split(|c| !word(c)).collect();
    let named = names.iter().filter(|n| words.contains(n)).count();
    topic.contains(' ')
        && (item.starts_with("lib/") && item.split(' ').any(|w| w == file)
            || words.contains(&"library") && named > 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimum(versions: &Versions, id: &str) -> Option<String> {
        versions.of(id).0.map(|r| r.version)
    }

    #[test]
    fn a_skill_states_a_minimum_for_the_libraries_it_loads() {
        let mut v = Versions::new(Version::new(0, 8, 0));
        v.read_skill(
            "skill/f",
            "f.md",
            "# F\n\nBoth are compiled into `pscat` 0.7.0 and later; load them with\n\
             `(lib/a.ps) run`.\n\nAlso `(lib/b.ps) run`.\n",
        );
        for id in ["skill/f", "library/a"] {
            assert_eq!(minimum(&v, id).as_deref(), Some(">=0.7.0"), "{id}");
        }
        assert!(v.of("library/a").1.starts_with("f.md:3: "));
        assert_eq!(minimum(&v, "library/b"), None);
        assert!(v.of("library/b").1.starts_with("Taken from pscat 0.8.0."));
    }

    #[test]
    fn only_an_entry_that_introduces_a_library_counts() {
        let names = &["mkcode", "drawcode"][..];
        for (entry, expected) in [
            ("Add lib/x.ps: lettering (#1)", true),
            ("Add paper textures (x) (#1)", true),
            ("Add ribbon strokes to a new x library (#1)", true),
            ("Fill algorithms: lib/x.ps and more (#1)", true),
            ("Codes: native mkcode/drawcode library, guide", false),
            ("Bar codes: native mkcode/drawcode library, guide", true),
            ("Bar codes: a mkcode library", false),
            ("Add layout procedures to x (#1)", false),
            ("Add an option to lib/x.ps (#1)", false),
            ("Add lib/xx.ps: other (#1)", false),
            ("lib/x.ps: honor orientation (#1)", false),
            ("x: a screen fades smoothly (#1)", false),
            ("docs: lib/x.ps header (#1)", false),
            ("Document x.ps/y.ps (#1)", false),
            ("Skills and docs: mkcode/drawcode spacing", false),
        ] {
            assert_eq!(introduces(entry, "lib/x.ps", names), expected, "{entry}");
        }
    }

    #[test]
    fn the_changelog_gives_the_release_and_loaders_inherit_it() {
        let mut v = Versions::new(Version::new(0, 8, 0));
        v.read_changelog(
            "# Changelog\n\n## [0.9.0] - x\n- Add lib/late.ps\n## [0.7.0] - x\n- Add lib/new.ps\n\
             - old: a fix\n## [0.6.0] - x\n- Add lib/old.ps\n- plain: a fix\n",
        );
        for name in ["new", "old", "plain", "late"] {
            v.read_library(&format!("library/{name}"), &format!("lib/{name}.ps"), &[]);
        }
        v.inherit(
            "library/old",
            &["library/new".into(), "library/plain".into()],
        );
        v.inherit("library/new", &["library/old".into()]);
        v.inherit("example/e", &["library/plain".into(), "library/new".into()]);
        v.inherit("example/f", &["library/plain".into()]);
        for (id, expected) in [
            ("library/new", Some(">=0.7.0")),
            ("library/old", Some(">=0.7.0")),
            ("library/plain", None),
            ("library/late", None),
            ("example/e", Some(">=0.7.0")),
            ("example/f", None),
        ] {
            assert_eq!(minimum(&v, id).as_deref(), expected, "{id}");
        }
        let basis = v.of("example/e").1;
        assert!(
            basis.starts_with("It loads library/new. CHANGELOG.md:6: "),
            "{basis}"
        );
    }
}
