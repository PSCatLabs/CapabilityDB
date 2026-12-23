//! Which pscat versions a resource works with, as far as the source says.

use std::collections::{HashMap, HashSet};

use capdb_core::collection::Requirement;
use semver::Version;

use crate::postscript::run_calls;

pub const POLICY: &str = "docs/STABILITY.md";
pub const CHANGELOG: &str = "CHANGELOG.md";

/// Libraries have no version or minimum of their own: they ship inside a
/// release. So the lower bound is that release, unless a skill states an
/// earlier one or the changelog names the library under one. Before 1.0 the stability policy keeps a stable surface through
/// patch releases, and through the next minor release if it is not deprecated
/// yet; that gives the upper bound. Without that policy, only the release is
/// claimed.
#[derive(Debug)]
pub struct Versions {
    release: Version,
    /// Lines of the policy: patch releases, and minor releases.
    promises: Option<(usize, usize)>,
    /// Entries of the changelog: release, line and text.
    changes: Vec<(Version, usize, String)>,
    /// Resource id to an earlier release, and what says so.
    stated: HashMap<String, (Version, String)>,
}

impl Versions {
    pub fn new(release: Version, policy: Option<&str>) -> Self {
        let line = |text: &str| {
            let mut lines = policy?.lines();
            Some(lines.position(|l| l.contains(text))? + 1)
        };
        let promises = line("never breaks a stable")
            .zip(line("at least one minor release after"))
            .filter(|_| release.major == 0);
        Versions {
            release,
            promises,
            changes: Vec::new(),
            stated: HashMap::new(),
        }
    }

    pub fn has_policy(&self) -> bool {
        self.promises.is_some()
    }

    /// Looks for "compiled into `pscat` 0.7.0 and later" in a skill. It holds
    /// for the skill and for the libraries loaded in the same paragraph.
    pub fn read_skill(&mut self, id: &str, file: &str, text: &str) {
        let mut line = 1;
        for paragraph in text.split("\n\n") {
            if let Some((_, rest)) = paragraph.split_once("compiled into `pscat` ")
                && let Some((version, _)) = rest.split_once(" and later")
                && let Ok(version) = Version::parse(version)
                && version < self.release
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
                && *release < self.release
            {
                self.changes.push((release.clone(), n, entry.to_owned()));
            }
        }
    }

    /// Looks for the oldest release whose notes name a library: by its file, as
    /// `name:` at the start of an entry, or by two of its public names. One
    /// name could be an ordinary word.
    pub fn read_library(&mut self, id: &str, file: &str, names: &[&str]) {
        let own = file.rsplit('/').next().unwrap_or(file);
        let topic = format!("{}:", own.trim_end_matches(".ps"));
        let mentions = |entry: &str| {
            let words: HashSet<&str> = entry
                .split(|c: char| !(c.is_alphanumeric() || "-_./".contains(c)))
                .flat_map(|w| [w, w.trim_matches('.')])
                .collect();
            let parts: HashSet<&str> = words.iter().flat_map(|w| w.split('/')).collect();
            words.contains(file)
                || parts.contains(own)
                || entry.starts_with(&topic)
                || names.iter().filter(|n| parts.contains(*n)).count() > 1
        };
        let oldest = self
            .changes
            .iter()
            .filter(|(_, _, entry)| mentions(entry))
            .min_by(|a, b| a.0.cmp(&b.0));
        if let Some((version, line, _)) = oldest
            && !self.stated.contains_key(id)
        {
            let basis = format!(
                "{CHANGELOG}:{line}: named in the notes of pscat {version}. Parts of it may be \
                 newer."
            );
            self.stated.insert(id.to_owned(), (version.clone(), basis));
        }
    }

    /// A library also needs what the libraries it loads need.
    pub fn raise(&mut self, id: &str, needs: &[String]) {
        for other in needs {
            let theirs = self.stated.get(other).cloned();
            match (self.stated.get(id), theirs) {
                (Some((own, _)), Some((version, basis))) if version > *own => {
                    let basis = format!("It loads {other}. {basis}");
                    self.stated.insert(id.to_owned(), (version, basis));
                }
                (Some((own, _)), None) if *own < self.release => {
                    let release = &self.release;
                    let basis = format!(
                        "Shipped in pscat {release}. It loads {other}, for which no lower \
                         minimum is stated."
                    );
                    self.stated.insert(id.to_owned(), (release.clone(), basis));
                }
                _ => {}
            }
        }
    }

    /// The requirement of a resource, and what it rests on.
    pub fn of(&self, id: &str) -> (Requirement, String) {
        let release = &self.release;
        let (lowest, mut basis) = match self.stated.get(id) {
            Some((version, basis)) => (version, basis.clone()),
            None => (
                release,
                format!("Shipped in pscat {release}; no lower minimum is stated."),
            ),
        };
        let range = match self.promises {
            Some((patch, minor)) => {
                let next = release.minor + 1;
                basis.push_str(&format!(
                    " {POLICY}:{patch}: a patch release never breaks a stable surface. \
                     {POLICY}:{minor}: one is removed at least one minor release after it is \
                     deprecated, so 0.{next} keeps what {release} does not deprecate. Read from \
                     the source, not tested. Rendered pixels may differ."
                ));
                format!(">={lowest}, <0.{}.0", next + 1)
            }
            None if lowest == release => format!("={release}"),
            None => format!(">={lowest}, <={release}"),
        };
        let requirement = Requirement {
            runtime: "pscat".into(),
            version: range,
        };
        (requirement, basis)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use capdb_core::search::{Compatibility, compatibility};

    use super::*;

    const TEXT: &str = "A **patch** release never breaks a stable\n surface.\n\n\
                        that comes **at least one minor release after** it\n";

    fn works(versions: &Versions, id: &str, have: &str) -> bool {
        let runtimes = BTreeMap::from([("pscat".to_owned(), have.to_owned())]);
        compatibility(&[versions.of(id).0], &runtimes) == Compatibility::Compatible
    }

    #[test]
    fn the_range_is_what_the_policy_promises() {
        let mut v = Versions::new(Version::new(0, 8, 0), Some(TEXT));
        v.read_skill(
            "skill/f",
            "f.md",
            "# F\n\nBoth are compiled into `pscat` 0.7.0 and later; load them with\n\
             `(lib/a.ps) run`.\n\nAlso `(lib/b.ps) run`.\n",
        );
        for (id, have, expected) in [
            ("library/b", "0.7.1", false),
            ("library/b", "0.8.0", true),
            ("library/b", "0.8.1", true),
            ("library/b", "0.9.0", true),
            ("library/b", "0.9.0-rc.1", true),
            ("library/b", "0.10.0", false),
            ("library/a", "0.6.3", false),
            ("library/a", "0.7.0", true),
            ("skill/f", "0.7.1", true),
        ] {
            assert_eq!(works(&v, id, have), expected, "{id} {have}");
        }
        assert!(v.of("library/a").1.starts_with("f.md:3: "));
        assert!(v.of("library/b").1.contains("docs/STABILITY.md:4"));
    }

    #[test]
    fn the_changelog_gives_older_releases() {
        let mut v = Versions::new(Version::new(0, 8, 0), Some(TEXT));
        v.read_changelog(
            "# Changelog\n\n## [0.8.0] - x\n- lib/new.ps: added\n## [0.7.0] - x\n\
             - Codes: native mkcode/drawcode library\n- warp: a fix\n- a tree and a burst\n\
             ## [0.6.0] - x\n- Old lib/old.ps.\n- draw a warp and a tree\n",
        );
        for (name, names, expected) in [
            ("new", &["x"][..], ">=0.8.0"),
            ("codes", &["mkcode", "drawcode"], ">=0.7.0"),
            ("warp", &[], ">=0.7.0"),
            ("old", &[], ">=0.6.0"),
            ("shapes", &["tree", "star"], ">=0.8.0"),
        ] {
            let id = format!("library/{name}");
            v.read_library(&id, &format!("lib/{name}.ps"), names);
            let (requirement, basis) = v.of(&id);
            assert!(requirement.version.starts_with(expected), "{name}: {basis}");
        }
        v.raise("library/old", &["library/warp".into()]);
        assert!(v.of("library/old").0.version.starts_with(">=0.7.0"));
        assert!(v.of("library/old").1.contains("CHANGELOG.md:7"));
        v.raise("library/warp", &["library/new".into()]);
        assert!(v.of("library/warp").0.version.starts_with(">=0.8.0"));
    }

    #[test]
    fn without_a_policy_only_the_release_is_claimed() {
        let v = Versions::new(Version::new(0, 8, 0), None);
        assert!(!v.has_policy());
        assert_eq!(v.of("x").0.version, "=0.8.0");
        assert!(!Versions::new(Version::new(1, 2, 0), Some(TEXT)).has_policy());
    }
}
