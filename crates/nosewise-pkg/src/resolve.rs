//! Chooses one version of each package: the newest that fits, going back when
//! a choice turns out wrong. Every step follows sorted order, so the result
//! does not depend on the order of requests or of an index.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use nosewise_core::collection::Requirement;
use nosewise_core::search::{Compatibility, compatibility};
use semver::{Version, VersionReq};

use crate::model::{Listed, MAX_PACKAGES};
use crate::{Digest, Error, Index, Manifest, Name, Release, Result, Runtime};

/// Most versions looked at before giving up. A hostile index can ask for more
/// work than anyone has time for.
const MAX_STEPS: usize = 100_000;
/// Most lines of explanation.
const MAX_REASONS: usize = 8;

/// Where the resolver reads releases from.
pub trait Catalog {
    /// `None` if there is no such package.
    fn index(&mut self, name: &Name) -> Result<Option<Index>>;
    fn release(&mut self, name: &Name, listed: &Listed) -> Result<Release>;
}

pub type Chosen = BTreeMap<Name, Listed>;

pub fn resolve(
    requested: &BTreeMap<Name, VersionReq>,
    catalog: &mut dyn Catalog,
    runtime: &dyn Runtime,
) -> Result<Chosen> {
    let mut solver = Solver {
        requested,
        catalog,
        runtime,
        indexes: BTreeMap::new(),
        releases: HashMap::new(),
        asks: BTreeMap::new(),
        chosen: BTreeMap::new(),
        steps: 0,
        reasons: Vec::new(),
    };
    for (name, req) in requested {
        solver
            .asks
            .insert(name.clone(), vec![(None, req.to_owned())]);
    }
    if solver.solve()?.is_none() {
        let chosen = solver.chosen.into_iter();
        return Ok(chosen.map(|(name, c)| (name, c.listed)).collect());
    }
    Err(Error::Conflict(format!(
        "no set of versions fits together:\n{}",
        solver.reasons.join("\n")
    )))
}

/// Why this package cannot run here, if so.
pub fn unfit(needs: &Manifest, runtime: &dyn Runtime) -> Result<Option<String>> {
    let (name, have) = (runtime.name(), runtime.version());
    let Some(wants) = needs.runtime.get(name) else {
        let others: Vec<_> = needs.runtime.keys().map(String::as_str).collect();
        return Ok(Some(format!("is for {}, not {name}", others.join(", "))));
    };
    let requirement = [Requirement {
        runtime: name.into(),
        version: wants.to_string(),
    }];
    let runtimes = BTreeMap::from([(name.to_owned(), have.to_string())]);
    match compatibility(&requirement, &runtimes) {
        Compatibility::Incompatible { reason } => return Ok(Some(reason)),
        // Search shows such a result and says it is unsure. Installing needs
        // a yes or a no.
        Compatibility::Unknown { .. } => {
            return Ok(Some(format!(
                "needs {name} {wants}, and {have} is a pre-release that may lack something"
            )));
        }
        Compatibility::Compatible | Compatibility::Unstated => {}
    }
    if needs.provided.is_empty() {
        return Ok(None);
    }
    let there = runtime.built_in(&needs.provided.iter().cloned().collect())?;
    let missing = needs.provided.iter().find(|p| !there.contains(*p));
    Ok(missing.map(|p| format!("needs {p}, which {name} {have} does not have built in")))
}

struct Choice {
    listed: Listed,
    release: Rc<Release>,
}

struct Solver<'a> {
    requested: &'a BTreeMap<Name, VersionReq>,
    catalog: &'a mut dyn Catalog,
    runtime: &'a dyn Runtime,
    /// Newest version first.
    indexes: BTreeMap<Name, Option<Rc<Vec<Listed>>>>,
    /// Releases read so far, and why one does not fit the runtime.
    releases: HashMap<(Name, Digest), (Rc<Release>, Option<String>)>,
    /// Who asks for a package, and for what. `None` is the user.
    asks: BTreeMap<Name, Vec<(Option<Name>, VersionReq)>>,
    chosen: BTreeMap<Name, Choice>,
    steps: usize,
    reasons: Vec<String>,
}

impl Solver<'_> {
    /// Chooses everything that is still open. If that is impossible, undoes
    /// its choices and returns the packages chosen earlier that are to blame:
    /// as long as they all stay, it fails again.
    fn solve(&mut self) -> Result<Option<BTreeSet<Name>>> {
        let open = |n: &&Name| !self.chosen.contains_key(*n);
        let next = self.requested.keys().find(open);
        let Some(name) = next.or_else(|| self.asks.keys().find(open)).cloned() else {
            return Ok(None);
        };
        if self.chosen.len() >= MAX_PACKAGES {
            return Err(Error::Refused(format!("over {MAX_PACKAGES} packages")));
        }
        let asks = self.asks[&name].clone();
        let mut blame: BTreeSet<Name> = asks.iter().filter_map(|(who, _)| who.clone()).collect();
        let mut notes = Vec::new();
        let mut tried = false;

        let versions = self.versions(&name)?;
        for listed in versions.iter().flat_map(|v| v.iter()) {
            self.steps += 1;
            if self.steps > MAX_STEPS {
                return Err(Error::Refused(format!(
                    "gave up after looking at {MAX_STEPS} versions. Ask for exact versions of \
                     some packages. So far:\n{}",
                    self.reasons.join("\n")
                )));
            }
            if !asks.iter().all(|(_, req)| req.matches(&listed.version)) {
                continue;
            }
            let (release, unfit) = self.release(&name, listed)?;
            let clash = match unfit {
                Some(why) => Some(why),
                None => self.clash(&name, &release, &mut blame),
            };
            if let Some(why) = clash {
                notes.push(format!("    {} {why}", listed.version));
                continue;
            }

            tried = true;
            for (dep, req) in &release.package.dependencies {
                let ask = (Some(name.clone()), req.clone());
                self.asks.entry(dep.clone()).or_default().push(ask);
            }
            let choice = Choice {
                listed: listed.clone(),
                release: release.clone(),
            };
            self.chosen.insert(name.clone(), choice);
            let Some(causes) = self.solve()? else {
                return Ok(None);
            };
            self.chosen.remove(&name);
            for dep in release.package.dependencies.keys() {
                let asks = self.asks.get_mut(dep).expect("pushed above");
                asks.pop();
                if asks.is_empty() {
                    self.asks.remove(dep);
                }
            }
            if !causes.contains(&name) {
                // Another version of this package would fail in the same way.
                return Ok(Some(causes));
            }
            blame.extend(causes);
        }
        blame.remove(&name);
        if !tried {
            self.explain(&name, &asks, versions.as_deref(), &notes);
        }
        Ok(Some(blame))
    }

    /// Why a release does not go with what is chosen already.
    fn clash(&self, name: &Name, release: &Release, blame: &mut BTreeSet<Name>) -> Option<String> {
        for (dep, req) in &release.package.dependencies {
            let Some(choice) = self.chosen.get(dep) else {
                continue;
            };
            if !req.matches(&choice.listed.version) {
                blame.insert(dep.clone());
                return Some(format!(
                    "asks for {dep} {req}, but {} is chosen; {}",
                    choice.listed.version,
                    self.wishes(&self.asks[dep])
                ));
            }
            if let Some(path) = self.path(dep, name) {
                blame.extend(path.iter().filter(|n| *n != name).cloned());
                let path: Vec<_> = path.iter().map(Name::to_string).collect();
                return Some(format!("makes a cycle: {name} -> {}", path.join(" -> ")));
            }
        }
        None
    }

    /// The way from one package to another along chosen dependencies.
    fn path(&self, from: &Name, to: &Name) -> Option<Vec<Name>> {
        let mut paths = vec![vec![from.clone()]];
        let mut seen = HashSet::new();
        while let Some(path) = paths.pop() {
            let last = path.last().expect("never empty");
            if last == to {
                return Some(path);
            }
            if !seen.insert(last.clone()) {
                continue;
            }
            let choice = self.chosen.get(last);
            for dep in choice
                .iter()
                .flat_map(|c| c.release.package.dependencies.keys())
            {
                paths.push([&path[..], std::slice::from_ref(dep)].concat());
            }
        }
        None
    }

    fn versions(&mut self, name: &Name) -> Result<Option<Rc<Vec<Listed>>>> {
        if let Some(known) = self.indexes.get(name) {
            return Ok(known.clone());
        }
        let versions = self.catalog.index(name)?.map(|index| {
            let mut releases = index.releases;
            releases.sort_by(|a, b| b.version.cmp(&a.version));
            Rc::new(releases)
        });
        self.indexes.insert(name.clone(), versions.clone());
        Ok(versions)
    }

    fn release(&mut self, name: &Name, listed: &Listed) -> Result<(Rc<Release>, Option<String>)> {
        let key = (name.clone(), listed.sha256.clone());
        if let Some(known) = self.releases.get(&key) {
            return Ok(known.clone());
        }
        let release = Rc::new(self.catalog.release(name, listed)?);
        let found = (release.clone(), unfit(&release.package, self.runtime)?);
        self.releases.insert(key, found.clone());
        Ok(found)
    }

    fn wishes(&self, asks: &[(Option<Name>, VersionReq)]) -> String {
        let wishes: Vec<_> = asks
            .iter()
            .map(|(who, req)| match who {
                None => format!("you ask for {req}"),
                Some(who) => {
                    let version = self.chosen.get(who).map(|c| &c.listed.version);
                    let version = version.map(Version::to_string).unwrap_or_default();
                    format!("{who} {version} asks for {req}")
                }
            })
            .collect();
        wishes.join(", ")
    }

    fn explain(
        &mut self,
        name: &Name,
        asks: &[(Option<Name>, VersionReq)],
        versions: Option<&Vec<Listed>>,
        notes: &[String],
    ) {
        let wishes = self.wishes(asks);
        let mut reason = match versions {
            None => format!("  {name} is not in the registry; {wishes}"),
            Some(versions) => {
                let mut newest: Vec<_> = versions.iter().map(|l| l.version.to_string()).collect();
                if newest.len() > 5 {
                    newest.truncate(5);
                    newest.push("...".into());
                }
                format!(
                    "  no version of {name} fits: {wishes}; the registry has {}",
                    if newest.is_empty() {
                        "none".into()
                    } else {
                        newest.join(", ")
                    }
                )
            }
        };
        for note in notes.iter().take(5) {
            reason.push('\n');
            reason.push_str(note);
        }
        if self.reasons.len() < MAX_REASONS && !self.reasons.contains(&reason) {
            self.reasons.push(reason);
        }
    }
}

/// Dependencies first; packages that do not depend on each other by name.
pub fn load_order(packages: &BTreeMap<Name, &Manifest>) -> Result<Vec<Name>> {
    let links = packages
        .iter()
        .flat_map(|(name, m)| m.dependencies.keys().map(move |dep| (dep, name)));
    sort(packages.keys().collect(), links)
        .map(|order| order.into_iter().cloned().collect())
        .map_err(|left| {
            let left: Vec<_> = left.iter().map(|n| n.to_string()).collect();
            Error::Conflict(format!("a cycle among {}", left.join(", ")))
        })
}

/// The files wanted from the runtime, merged so that each package's own order
/// holds. `packages` is in load order.
pub fn provided_order(packages: &[&Manifest]) -> Result<Vec<String>> {
    let lists = || packages.iter().map(|m| &m.provided);
    let mut all: Vec<&String> = Vec::new();
    let mut seen = HashSet::new();
    for path in lists().flatten() {
        if seen.insert(path) {
            all.push(path);
        }
    }
    let position: HashMap<_, _> = all.iter().enumerate().map(|(i, p)| (*p, i)).collect();
    let links = lists().flat_map(|l| l.windows(2).map(|w| (position[&w[0]], position[&w[1]])));
    match sort((0..all.len()).collect(), links) {
        Ok(order) => Ok(order.into_iter().map(|i| all[i].clone()).collect()),
        Err(left) => {
            let left: HashSet<_> = left.into_iter().map(|i| all[i]).collect();
            let lines = packages.iter().filter_map(|m| {
                let part = m.provided.iter().filter(|p| left.contains(p));
                let part: Vec<_> = part.map(String::as_str).collect();
                (part.len() > 1).then(|| format!("  {}: {}", m.name, part.join(", ")))
            });
            Err(Error::Conflict(format!(
                "packages want the runtime's files in different orders:\n{}",
                lines.collect::<Vec<_>>().join("\n")
            )))
        }
    }
}

/// Topological order, the smallest first where there is a choice. The error
/// holds what is on or behind a cycle.
fn sort<T: Ord + Copy>(
    items: BTreeSet<T>,
    links: impl Iterator<Item = (T, T)>,
) -> Result<Vec<T>, BTreeSet<T>> {
    let mut after: BTreeMap<T, Vec<T>> = BTreeMap::new();
    let mut waits: BTreeMap<T, usize> = items.iter().map(|i| (*i, 0)).collect();
    for (first, then) in links {
        after.entry(first).or_default().push(then);
        *waits.entry(then).or_default() += 1;
    }
    let mut ready: BTreeSet<T> = items.iter().filter(|i| waits[i] == 0).copied().collect();
    let mut order = Vec::new();
    while let Some(item) = ready.pop_first() {
        order.push(item);
        for then in after.remove(&item).unwrap_or_default() {
            let count = waits.get_mut(&then).expect("counted above");
            *count -= 1;
            if *count == 0 {
                ready.insert(then);
            }
        }
    }
    if order.len() == items.len() {
        Ok(order)
    } else {
        let done: BTreeSet<T> = order.into_iter().collect();
        Err(items.difference(&done).copied().collect())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::model::{FileEntry, INDEX_FORMAT, PACKAGE_FORMAT, RELEASE_FORMAT};

    /// A runtime with `lib/base.x` and `lib/extra.x` built in.
    pub struct Node(pub Version);

    impl Node {
        pub fn new(version: &str) -> Self {
            Node(version.parse().unwrap())
        }
    }

    impl Runtime for Node {
        fn name(&self) -> &str {
            "node"
        }
        fn version(&self) -> &Version {
            &self.0
        }
        fn built_in(&self, paths: &BTreeSet<String>) -> Result<BTreeSet<String>> {
            let own = ["lib/base.x", "lib/extra.x"];
            Ok(paths
                .iter()
                .filter(|p| own.contains(&p.as_str()))
                .cloned()
                .collect())
        }
    }

    #[derive(Default)]
    struct Shelf {
        releases: BTreeMap<Name, Vec<(Listed, Release)>>,
        reads: usize,
    }

    impl Catalog for Shelf {
        fn index(&mut self, name: &Name) -> Result<Option<Index>> {
            Ok(self.releases.get(name).map(|r| Index {
                format: INDEX_FORMAT.into(),
                name: name.clone(),
                releases: r.iter().map(|(l, _)| l.clone()).collect(),
            }))
        }
        fn release(&mut self, name: &Name, listed: &Listed) -> Result<Release> {
            self.reads += 1;
            let mut all = self.releases[name].iter();
            Ok(all.find(|(l, _)| l == listed).unwrap().1.clone())
        }
    }

    fn reqs(needs: &str) -> BTreeMap<Name, VersionReq> {
        needs
            .split(';')
            .filter(|s| !s.trim().is_empty())
            .map(|s| {
                let (name, req) = s.trim().split_once(' ').unwrap();
                (format!("t/{name}").parse().unwrap(), req.parse().unwrap())
            })
            .collect()
    }

    /// `"a 1.0.0: b ^1; c ^2"`, with `@>=2` before the colon for the runtime.
    fn shelf(lines: &[&str]) -> Shelf {
        let mut shelf = Shelf::default();
        for line in lines {
            let (head, needs) = line.split_once(':').unwrap();
            let (head, runtime) = head.split_once('@').unwrap_or((head, "*"));
            let (name, version) = head.trim().split_once(' ').unwrap();
            let name: Name = format!("t/{name}").parse().unwrap();
            let release = Release {
                format: RELEASE_FORMAT.into(),
                package: Manifest {
                    format: PACKAGE_FORMAT.into(),
                    name: name.clone(),
                    version: version.parse().unwrap(),
                    license: "MIT".into(),
                    summary: "Test".into(),
                    entry: "main.x".into(),
                    provided: vec![],
                    runtime: BTreeMap::from([("node".into(), runtime.parse().unwrap())]),
                    dependencies: reqs(needs),
                },
                files: vec![FileEntry {
                    path: "main.x".into(),
                    size: 0,
                    sha256: Digest::of(b""),
                }],
            };
            let listed = Listed {
                version: version.parse().unwrap(),
                sha256: Digest::of(line.as_bytes()),
            };
            let all = shelf.releases.entry(name).or_default();
            all.push((listed, release));
        }
        shelf
    }

    fn run(lines: &[&str], want: &str) -> Result<String> {
        solve_with(&mut shelf(lines), want, "1.0.0")
    }

    fn solve_with(shelf: &mut Shelf, want: &str, runtime: &str) -> Result<String> {
        let chosen = resolve(&reqs(want), shelf, &Node::new(runtime))?;
        let show = |(n, l): (&Name, &Listed)| format!("{} {}", &n.to_string()[2..], l.version);
        Ok(chosen.iter().map(show).collect::<Vec<_>>().join(", "))
    }

    fn error(lines: &[&str], want: &str) -> String {
        run(lines, want).unwrap_err().to_string()
    }

    #[test]
    fn the_newest_version_by_number_wins() {
        let lines = ["a 0.9.0:", "a 0.10.0:", "a 0.2.0:"];
        assert_eq!(run(&lines, "a *").unwrap(), "a 0.10.0");
        assert_eq!(run(&lines, "a <0.10").unwrap(), "a 0.9.0");
    }

    #[test]
    fn a_pre_release_has_to_be_asked_for() {
        let lines = ["a 1.0.0:", "a 1.1.0-rc.1:"];
        assert_eq!(run(&lines, "a *").unwrap(), "a 1.0.0");
        assert_eq!(run(&lines, "a >=1.1.0-rc.1").unwrap(), "a 1.1.0-rc.1");
        assert!(run(&["a 1.1.0-rc.1:"], "a ^1").is_err());
    }

    #[test]
    fn goes_back_to_an_older_version_when_needed() {
        // a 2 needs c 2, but b only works with c 1.
        let lines = [
            "a 2.0.0: c ^2",
            "a 1.0.0: c ^1",
            "b 1.0.0: c ^1",
            "c 1.0.0:",
            "c 2.0.0:",
        ];
        assert_eq!(
            run(&lines, "a *; b *").unwrap(),
            "a 1.0.0, b 1.0.0, c 1.0.0"
        );
        // A dependency that is missing or in a cycle also only rules out one version.
        let lines = ["a 2.0.0: gone *", "a 1.0.0:"];
        assert_eq!(run(&lines, "a *").unwrap(), "a 1.0.0");
        let lines = ["a 1.0.0: b *", "b 2.0.0: a *", "b 1.0.0:"];
        assert_eq!(run(&lines, "a *").unwrap(), "a 1.0.0, b 1.0.0");
    }

    #[test]
    fn a_conflict_names_who_asked_for_what() {
        let lines = ["a 1.0.0: c ^1", "b 1.0.0: c ^2", "c 1.0.0:", "c 2.0.0:"];
        let e = error(&lines, "a *; b *");
        for part in [
            "no version of t/c fits",
            "t/a 1.0.0 asks for ^1",
            "t/b 1.0.0 asks for ^2",
            "the registry has 2.0.0, 1.0.0",
        ] {
            assert!(e.contains(part), "{e}");
        }
        // The same when one side is chosen before the other is seen.
        let lines = ["a 1.0.0: b *; z *", "b 1.0.0:", "b 2.0.0:", "z 1.0.0: b ^1"];
        assert_eq!(run(&lines, "a *").unwrap(), "a 1.0.0, b 1.0.0, z 1.0.0");
        let e = error(&lines, "a *; b ^2");
        assert!(e.contains("asks for t/b ^1, but 2.0.0 is chosen"), "{e}");
        assert!(e.contains("you ask for ^2"), "{e}");
    }

    #[test]
    fn missing_packages_and_cycles_are_explained() {
        let e = error(&["a 1.0.0: gone ^1"], "a *");
        assert!(e.contains("t/gone is not in the registry"), "{e}");
        assert!(e.contains("t/a 1.0.0 asks for ^1"), "{e}");
        let e = error(&["a 1.0.0: b *", "b 1.0.0: c *", "c 1.0.0: a *"], "a *");
        assert!(e.contains("makes a cycle: t/c -> t/a -> t/b -> t/c"), "{e}");
    }

    #[test]
    fn the_runtime_decides_too() {
        let lines = ["a 2.0.0 @>=2:", "a 1.0.0 @>=1:"];
        let go = |want: &str, runtime: &str| solve_with(&mut shelf(&lines), want, runtime);
        assert_eq!(go("a *", "1.5.0").unwrap(), "a 1.0.0");
        assert_eq!(go("a *", "2.0.0").unwrap(), "a 2.0.0");
        let e = go("a ^2", "1.5.0").unwrap_err().to_string();
        assert!(e.contains("needs node >=2, have 1.5.0"), "{e}");
    }

    #[test]
    fn a_pre_release_of_the_runtime_is_judged_like_in_search() {
        let fits = |needs: &str, have: &str| {
            let line = format!("a 1.0.0 @{needs}:");
            solve_with(&mut shelf(&[&line]), "a *", have).is_ok()
        };
        assert!(fits(">=0.7.1", "0.9.0-rc.1"));
        assert!(fits(">=0.9.0-rc.1", "0.9.0-rc.1"));
        assert!(!fits(">=0.9.0", "0.9.0-rc.1"), "it may lack something");
        assert!(!fits(">=0.10.0", "0.9.0"));
    }

    #[test]
    fn missing_built_in_files_rule_a_version_out() {
        let mut shelf = shelf(&["a 1.0.0:", "a 2.0.0:"]);
        let all = shelf.releases.values_mut().next().unwrap();
        all[0].1.package.provided = vec!["lib/base.x".into()];
        all[1].1.package.provided = vec!["lib/new.x".into()];
        assert_eq!(solve_with(&mut shelf, "a *", "1.0.0").unwrap(), "a 1.0.0");
        let e = solve_with(&mut shelf, "a ^2", "1.0.0").unwrap_err();
        assert!(e.to_string().contains("needs lib/new.x"), "{e}");
    }

    /// Small pseudo-random catalogs, compared with trying every combination.
    #[test]
    fn finds_an_answer_exactly_when_there_is_one() {
        let mut seed = 7u32;
        let mut random = |n: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) % n
        };
        let names = ["a", "b", "c", "d", "e"];
        let (mut solved, mut failed) = (0, 0);
        for _ in 0..400 {
            let mut lines = Vec::new();
            for name in names {
                for version in 1..=3 {
                    let needs: Vec<_> = names
                        .iter()
                        .filter(|other| **other != name)
                        .filter_map(|other| match random(3) {
                            0 => Some(format!("{other} ^{}", 1 + random(3))),
                            _ => None,
                        })
                        .collect();
                    lines.push(format!("{name} {version}.0.0: {}", needs.join("; ")));
                }
            }
            let lines: Vec<_> = lines.iter().map(String::as_str).collect();
            let answer = run(&lines, "a *; b *");
            let mut reversed = lines.clone();
            reversed.reverse();
            match (&answer, run(&reversed, "b *; a *")) {
                (Ok(a), Ok(b)) => assert_eq!(*a, b),
                (Err(a), Err(b)) => assert_eq!(a.to_string(), b.to_string()),
                (a, b) => panic!("{a:?} but {b:?}"),
            }
            assert_eq!(answer.is_ok(), possible(&shelf(&lines)), "{lines:#?}");
            if let Ok(answer) = &answer {
                solved += 1;
                assert!(consistent(&shelf(&lines), answer), "{answer}: {lines:#?}");
            } else {
                failed += 1;
            }
        }
        assert!(solved > 50 && failed > 50, "{solved} solved, {failed} not");
    }

    type Pick<'a> = BTreeMap<&'a Name, &'a Release>;

    fn holds(pick: &Pick) -> bool {
        let all = pick.values().flat_map(|r| &r.package.dependencies);
        let fits = |(dep, req): (&Name, &VersionReq)| {
            pick.get(dep)
                .is_some_and(|r| req.matches(&r.package.version))
        };
        let manifests = pick
            .iter()
            .map(|(n, r)| ((*n).clone(), &r.package))
            .collect();
        all.into_iter().all(fits) && load_order(&manifests).is_ok()
    }

    fn consistent(shelf: &Shelf, answer: &str) -> bool {
        let wanted: BTreeSet<_> = answer.split(", ").collect();
        let pick = shelf.releases.iter().filter_map(|(name, all)| {
            let label = |r: &Release| format!("{} {}", &name.to_string()[2..], r.package.version);
            let mut all = all.iter().map(|(_, r)| r);
            all.find(|r| wanted.contains(label(r).as_str()))
                .map(|r| (name, r))
        });
        holds(&pick.collect())
    }

    /// Every way to leave out or pick each of five packages; a and b are wanted.
    fn possible(shelf: &Shelf) -> bool {
        let packages: Vec<_> = shelf.releases.iter().collect();
        (0..4usize.pow(5)).any(|code| {
            let mut pick = Pick::new();
            for (i, (name, all)) in packages.iter().enumerate() {
                match code / 4usize.pow(i as u32) % 4 {
                    0 if i < 2 => return false,
                    0 => {}
                    n => {
                        pick.insert(name, &all[n - 1].1);
                    }
                }
            }
            holds(&pick)
        })
    }

    #[test]
    fn work_is_bounded() {
        // 12 packages, each needing one of 11 holes for itself.
        let mut lines = Vec::new();
        for p in 0..12 {
            lines.extend((0..11).map(|h| format!("p{p} {h}.0.0: hole{h} ={p}.0.0")));
            lines.extend((0..11).map(|h| format!("hole{h} {p}.0.0:")));
        }
        let lines: Vec<_> = lines.iter().map(String::as_str).collect();
        let want: Vec<_> = (0..12).map(|p| format!("p{p} *")).collect();
        let e = error(&lines, &want.join("; "));
        assert!(e.contains("gave up"), "{e}");

        // One package too many in a chain.
        let chain: Vec<_> = (0..=MAX_PACKAGES)
            .map(|i| format!("c{i} 1.0.0: c{} *", i + 1))
            .collect();
        let chain: Vec<_> = chain.iter().map(String::as_str).collect();
        assert!(error(&chain, "c0 *").contains("over"));
    }

    #[test]
    fn each_release_is_read_once() {
        let lines = [
            "a 1.0.0: c ^1",
            "b 1.0.0: c ^2",
            "b 2.0.0: c ^2",
            "c 1.0.0:",
            "c 2.0.0:",
        ];
        let mut shelf = shelf(&lines);
        solve_with(&mut shelf, "a *; b *", "1.0.0").unwrap_err();
        assert!(shelf.reads <= lines.len(), "{}", shelf.reads);
    }

    #[test]
    fn dependencies_load_first_and_provided_files_keep_their_order() {
        let shelf = shelf(&["a 1.0.0: z *", "b 1.0.0:", "z 1.0.0:"]);
        let mut manifests: BTreeMap<Name, Manifest> = shelf
            .releases
            .iter()
            .map(|(n, r)| (n.clone(), r[0].1.package.clone()))
            .collect();
        let order = load_order(&manifests.iter().map(|(n, m)| (n.clone(), m)).collect()).unwrap();
        let order: Vec<_> = order.iter().map(Name::to_string).collect();
        assert_eq!(order, ["t/b", "t/z", "t/a"]);

        let mut set = |name: &str, files: &[&str]| {
            let m = manifests.get_mut(&name.parse::<Name>().unwrap()).unwrap();
            m.provided = files.iter().map(|f| f.to_string()).collect();
        };
        set("t/a", &["one", "two", "three"]);
        set("t/b", &["zero", "two"]);
        set("t/z", &["three", "four"]);
        let list: Vec<_> = manifests.values().collect();
        assert_eq!(
            provided_order(&list).unwrap(),
            ["one", "zero", "two", "three", "four"]
        );
        let m = manifests.get_mut(&"t/b".parse::<Name>().unwrap()).unwrap();
        m.provided = vec!["two".into(), "one".into()];
        let list: Vec<_> = manifests.values().collect();
        let e = provided_order(&list).unwrap_err().to_string();
        assert!(
            e.contains("t/a: one, two") && e.contains("t/b: two, one"),
            "{e}"
        );
    }
}
