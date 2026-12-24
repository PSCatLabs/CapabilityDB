//! Environments: folders of installed packages that are replaced as a whole.
//!
//! `packages.lock` marks a folder as ours and says what is in it,
//! `releases/` keeps the release documents, and each package has the folder
//! that the [`Layout`] gives it. Together they are enough to check every file.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::{self, File};
use std::path::{Path, PathBuf};

use semver::{Version, VersionReq};

use crate::blobs::{Blobs, matches, open, read_capped, read_hashed};
use crate::model::{
    LOCK_FORMAT, Listed, Locked, LockedRuntime, MAX_LOCK_BYTES, MAX_RELEASE_BYTES, check,
    check_path, no_clashes, to_json,
};
use crate::registry::{Registry, lock};
use crate::resolve::{Catalog, load_order, provided_order, resolve, unfit};
use crate::{Digest, Error, Index, Layout, Lock, Name, Release, Result, Runtime, io_error};

pub const LOCK: &str = "packages.lock";
const RELEASES: &str = "releases";
/// Most bytes in one environment.
const MAX_ENV_BYTES: u64 = 4 * 1024 * 1024 * 1024;
/// Most bytes of indexes and releases read to resolve one request.
const MAX_CATALOG_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct Package {
    pub release: Release,
    /// The release document.
    bytes: Vec<u8>,
}

/// What an environment holds, in load order.
#[derive(Debug, Clone, PartialEq)]
pub struct Environment {
    pub lock: Lock,
    pub packages: Vec<Package>,
}

/// Something in an environment that is not as installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    Missing(String),
    Changed(String),
    /// Not from this tool.
    Extra(String),
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Problem::Missing(p) => write!(f, "missing: {p}"),
            Problem::Changed(p) => write!(f, "changed: {p}"),
            Problem::Extra(p) => write!(f, "not installed by this tool: {p:?}"),
        }
    }
}

pub struct Installer<'a> {
    pub env: &'a Path,
    pub cache: &'a Path,
    pub runtime: &'a dyn Runtime,
    pub layout: Layout,
}

#[derive(Debug)]
pub struct Installed {
    pub environment: Environment,
    /// Packages that the old environment had and the new one does not.
    pub dropped: Vec<Name>,
}

impl Installer<'_> {
    /// Chooses versions and makes the environment hold exactly the requested
    /// packages and what they depend on.
    pub fn install(
        &self,
        requested: &BTreeMap<Name, VersionReq>,
        registry: &str,
    ) -> Result<Installed> {
        check(!requested.is_empty(), || "no package is named".into())?;
        let env = locate(self.env)?;
        let old = replaceable(&env, self.layout)?;
        let mut store = Store::new(self.cache, Some(Registry::open(registry)?));
        let chosen = resolve(requested, &mut store, self.runtime)?;
        if let Some(old) = old.filter(|old| old.registry == registry) {
            for p in &old.packages {
                let now = chosen.get(&p.name).filter(|c| c.version == p.version);
                if now.is_some_and(|c| c.sha256 != p.sha256) {
                    return Err(Error::Refused(format!(
                        "the registry changed {} {} after it was installed here. A release must \
                         never change: ask its publisher, or use another version",
                        p.name, p.version
                    )));
                }
            }
        }
        let lock = Lock {
            format: LOCK_FORMAT.into(),
            registry: registry.into(),
            runtime: LockedRuntime {
                name: self.runtime.name().into(),
                version: self.runtime.version().clone(),
            },
            requested: requested.clone(),
            packages: chosen
                .into_iter()
                .map(|(name, listed)| Locked {
                    name,
                    version: listed.version,
                    sha256: listed.sha256,
                })
                .collect(),
        };
        self.build(&env, lock, &store)
    }

    /// Installs exactly what a lockfile says. Without a registry, everything
    /// has to be in the cache.
    pub fn install_locked(&self, lock: Lock, registry: Option<Registry>) -> Result<Installed> {
        let env = locate(self.env)?;
        replaceable(&env, self.layout)?;
        self.build(&env, lock, &Store::new(self.cache, registry))
    }

    fn build(&self, env: &Path, lock: Lock, store: &Store) -> Result<Installed> {
        let mut packages = Vec::new();
        for p in &lock.packages {
            let (release, bytes) = store.release(&p.name, &p.version, &p.sha256)?;
            if let Some(why) = unfit(&release.package, self.runtime)? {
                return Err(Error::Refused(format!("{} {why}", release.label())));
            }
            packages.push(Package { release, bytes });
        }
        let environment = Environment::new(lock, packages)?;
        environment.load_list(self.layout)?;
        let files = environment.files(self.layout)?;
        self.refuse_shadows(&files)?;

        for p in &environment.packages {
            store.fill(&p.release)?;
        }
        let work = Work::begin(env)?;
        let new = work.dir.join("new");
        environment.write(&new, self.layout, &store.blobs)?;
        // Asked again, because downloading may have taken a while.
        let old = replaceable(env, self.layout)?;
        work.swap(&new)?;
        drop(work);

        let kept = |name| environment.lock.packages.iter().any(|p| p.name == name);
        let old = old.into_iter().flat_map(|l| l.packages);
        let dropped = old.map(|p| p.name).filter(|n| !kept(n.clone())).collect();
        Ok(Installed {
            environment,
            dropped,
        })
    }

    /// A file that is found before one built into the runtime replaces it,
    /// for every program that uses the environment.
    fn refuse_shadows(&self, files: &BTreeMap<String, (u64, Digest)>) -> Result<()> {
        // Lower case too: some disks find a file by either spelling.
        let paths = files.keys().flat_map(|p| [p.clone(), p.to_lowercase()]);
        match self.runtime.built_in(&paths.collect())?.first() {
            None => Ok(()),
            Some(path) => Err(Error::Refused(format!(
                "{path} is built into {} {}, and a package must not replace it",
                self.runtime.name(),
                self.runtime.version()
            ))),
        }
    }
}

impl Environment {
    /// Checks that the packages belong together, and sorts them.
    fn new(mut lock: Lock, packages: Vec<Package>) -> Result<Self> {
        let mut by_name: BTreeMap<Name, Package> = packages
            .into_iter()
            .map(|p| (p.release.package.name.clone(), p))
            .collect();
        let needs = by_name.values().flat_map(|p| {
            let who = p.release.label();
            let needs = p.release.package.dependencies.iter();
            needs.map(move |(name, req)| (who.clone(), name, req))
        });
        let asked = lock
            .requested
            .iter()
            .map(|(n, r)| ("the user".into(), n, r));
        for (who, name, req) in needs.chain(asked) {
            let found = by_name.get(name).map(|p| &p.release.package.version);
            if !found.is_some_and(|v| req.matches(v)) {
                let found = found.map_or("does not have it".into(), |v| format!("has {v}"));
                return Err(Error::Conflict(format!(
                    "{who} asks for {name} {req}, but the lockfile {found}. Install without \
                     --locked to choose versions again"
                )));
            }
        }
        let manifests = by_name
            .iter()
            .map(|(n, p)| (n.clone(), &p.release.package))
            .collect();
        let order = load_order(&manifests)?;
        let packages: Vec<_> = order.iter().filter_map(|n| by_name.remove(n)).collect();
        lock.packages
            .sort_by_key(|p| order.iter().position(|n| *n == p.name));
        Ok(Environment { lock, packages })
    }

    /// Reads an environment's lockfile and release documents, not its files.
    pub fn open(env: &Path) -> Result<Self> {
        let lock = read_lock(&env.join(LOCK))?;
        let mut packages = Vec::new();
        for p in &lock.packages {
            let path = env.join(document(&p.name));
            let bytes = read_hashed(&path, &p.sha256, MAX_RELEASE_BYTES)?.ok_or_else(|| {
                Error::Refused(format!("{} is missing or changed", path.display()))
            })?;
            let release = parse(&p.name, &p.version, &bytes)?;
            packages.push(Package { release, bytes });
        }
        Environment::new(lock, packages)
    }

    /// The files to load, in order: the runtime's own, then each package's entry.
    pub fn load_list(&self, layout: Layout) -> Result<Vec<String>> {
        let manifests: Vec<_> = self.packages.iter().map(|p| &p.release.package).collect();
        let mut list = provided_order(&manifests)?;
        list.extend(
            manifests
                .iter()
                .map(|m| format!("{}/{}", layout(&m.name), m.entry)),
        );
        Ok(list)
    }

    /// Every file but the lockfile, by path.
    fn files(&self, layout: Layout) -> Result<BTreeMap<String, (u64, Digest)>> {
        let mut files = BTreeMap::new();
        let mut paths = vec![LOCK.to_owned()];
        let mut total = 0u64;
        for p in &self.packages {
            let name = &p.release.package.name;
            let folder = layout(name);
            check_path(&folder)?;
            let own = p
                .release
                .files
                .iter()
                .map(|f| (format!("{folder}/{}", f.path), (f.size, f.sha256.clone())));
            let document = (document(name), (p.bytes.len() as u64, Digest::of(&p.bytes)));
            for (path, file) in own.chain([document]) {
                total = total.saturating_add(file.0);
                paths.push(path.clone());
                files.insert(path, file);
            }
        }
        no_clashes(paths.iter().map(String::as_str))?;
        check(total <= MAX_ENV_BYTES, || {
            format!("the packages are over {MAX_ENV_BYTES} bytes together")
        })?;
        Ok(files)
    }

    fn write(&self, dir: &Path, layout: Layout, cache: &Blobs) -> Result<()> {
        fs::create_dir(dir).map_err(io_error(dir))?;
        let put = |path: &str, bytes: &[u8]| {
            let path = dir.join(path);
            fs::write(&path, bytes).map_err(io_error(&path))
        };
        let releases = dir.join(RELEASES);
        fs::create_dir(&releases).map_err(io_error(&releases))?;
        put(LOCK, &to_json(&self.lock))?;
        for p in &self.packages {
            let name = &p.release.package.name;
            put(&document(name), &p.bytes)?;
            for f in &p.release.files {
                let path = dir.join(layout(name)).join(&f.path);
                let parent = path.parent().expect("a file in a folder");
                fs::create_dir_all(parent).map_err(io_error(parent))?;
                let what = format!("{}: {}", p.release.label(), f.path);
                cache.copy_to(&what, &f.sha256, f.size, &path)?;
            }
        }
        Ok(())
    }
}

/// Reads a lockfile, or explains that there is none.
pub fn read_lock(path: &Path) -> Result<Lock> {
    let link = fs::symlink_metadata(path).is_ok_and(|m| m.is_symlink());
    let input = if link { None } else { open(path)? };
    let input = input.ok_or_else(|| {
        let mut message = format!("there is no lockfile {}", path.display());
        let work = path.parent().and_then(|env| work_dir(env).ok());
        if work.is_some_and(|w| w.join("old").exists()) {
            message.push_str(". An install was interrupted: run it again to restore the folder");
        }
        Error::Refused(message)
    })?;
    let bytes = read_capped(input, MAX_LOCK_BYTES).map_err(io_error(path))?;
    let bytes = bytes.ok_or_else(|| Error::Invalid(format!("over {MAX_LOCK_BYTES} bytes")));
    bytes
        .and_then(|b| Lock::read(&b))
        .map_err(|e| Error::Invalid(format!("{}: {e}", path.display())))
}

/// Compares every file with its hash. An empty list means all is as installed.
pub fn verify(env: &Path, layout: Layout) -> Result<Vec<Problem>> {
    let lock = read_lock(&env.join(LOCK))?;
    let mut problems = Vec::new();
    let mut packages = Vec::new();
    for p in &lock.packages {
        let path = document(&p.name);
        match read_hashed(&env.join(&path), &p.sha256, MAX_RELEASE_BYTES)? {
            Some(bytes) => {
                let release = parse(&p.name, &p.version, &bytes)?;
                packages.push(Package { release, bytes });
            }
            None if fs::symlink_metadata(env.join(&path)).is_ok() => {
                problems.push(Problem::Changed(path))
            }
            None => problems.push(Problem::Missing(path)),
        }
    }
    let known = Environment { lock, packages }.files(layout)?;
    let mut left: BTreeSet<&str> = known.keys().map(String::as_str).collect();
    let reported: BTreeSet<String> = problems
        .iter()
        .map(|p| match p {
            Problem::Missing(p) | Problem::Changed(p) | Problem::Extra(p) => p.clone(),
        })
        .chain([LOCK.to_owned()])
        .collect();
    let folders: BTreeSet<&str> = known
        .keys()
        .chain(&reported)
        .flat_map(|p| p.match_indices('/').map(|(i, _)| &p[..i]))
        .chain([RELEASES])
        .collect();

    let mut todo = vec![String::new()];
    while let Some(prefix) = todo.pop() {
        let dir = env.join(&prefix);
        for entry in fs::read_dir(&dir).map_err(io_error(&dir))? {
            let entry = entry.map_err(io_error(&dir))?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let path = format!("{prefix}{name}");
            let on_disk = entry.path();
            let kind = entry.file_type().map_err(io_error(&on_disk))?;
            if kind.is_file() && is_system_file(&name) {
                continue;
            }
            if kind.is_dir() && folders.contains(path.as_str()) {
                todo.push(format!("{path}/"));
            } else if let Some((size, sha256)) = known.get(&path) {
                left.remove(path.as_str());
                let same = kind.is_file() && matches(&on_disk, sha256, *size)?;
                if !same {
                    problems.push(Problem::Changed(path));
                }
            } else if !reported.contains(&path) {
                problems.push(Problem::Extra(path));
            }
        }
    }
    problems.extend(left.into_iter().map(|p| Problem::Missing(p.into())));
    problems.sort_by_key(Problem::to_string);
    Ok(problems)
}

/// Files that macOS adds to folders on its own.
fn is_system_file(name: &str) -> bool {
    name == ".DS_Store" || name.starts_with("._")
}

fn document(name: &Name) -> String {
    format!("{RELEASES}/{}.json", name.folder())
}

fn parse(name: &Name, version: &Version, bytes: &[u8]) -> Result<Release> {
    let release =
        Release::read(bytes).map_err(|e| Error::Invalid(format!("{name} {version}: {e}")))?;
    let package = &release.package;
    check(package.name == *name && package.version == *version, || {
        format!(
            "{name} {version}: the release document is about {}",
            release.label()
        )
    })?;
    Ok(release)
}

/// The cache, and the registry behind it unless we are offline.
struct Store {
    blobs: Blobs,
    registry: Option<Registry>,
    /// Bytes of indexes and releases that may still be read to resolve.
    budget: u64,
}

impl Store {
    fn new(cache: &Path, registry: Option<Registry>) -> Self {
        Store {
            blobs: Blobs::new(cache),
            registry,
            budget: MAX_CATALOG_BYTES,
        }
    }

    fn online(&self, what: &str) -> Result<&Registry> {
        self.registry.as_ref().ok_or_else(|| {
            Error::Refused(format!(
                "{what} is not in the cache, or is damaged there. Install once without --offline"
            ))
        })
    }

    fn release(
        &self,
        name: &Name,
        version: &Version,
        sha256: &Digest,
    ) -> Result<(Release, Vec<u8>)> {
        let what = format!("{name} {version}");
        if let Some(bytes) = self.blobs.read(sha256, MAX_RELEASE_BYTES)? {
            return Ok((parse(name, version, &bytes)?, bytes));
        }
        let bytes = self.online(&what)?.release(&what, sha256)?;
        let release = parse(name, version, &bytes)?;
        self.blobs
            .put(&what, sha256, bytes.len() as u64, &bytes[..])?;
        Ok((release, bytes))
    }

    /// Downloads the files that the cache lacks.
    fn fill(&self, release: &Release) -> Result<()> {
        for f in &release.files {
            if !self.blobs.holds(&f.sha256, f.size)? {
                let what = format!("{}: {}", release.label(), f.path);
                let input = self.online(&what)?.blob(&what, &f.sha256)?;
                self.blobs.put(&what, &f.sha256, f.size, input)?;
            }
        }
        Ok(())
    }

    fn spend(&mut self, bytes: usize) -> Result<()> {
        // Something for each request, so that tiny answers are limited too.
        let cost = bytes as u64 + 16 * 1024;
        self.budget = self.budget.checked_sub(cost).ok_or_else(|| {
            Error::Refused("gave up: the registry lists too much to choose from".into())
        })?;
        Ok(())
    }
}

impl Catalog for Store {
    fn index(&mut self, name: &Name) -> Result<Option<Index>> {
        let index = self.online(&format!("the index of {name}"))?.index(name)?;
        self.spend(index.as_ref().map_or(0, |i| i.releases.len() * 100))?;
        Ok(index)
    }

    fn release(&mut self, name: &Name, listed: &Listed) -> Result<Release> {
        let (release, bytes) = Store::release(self, name, &listed.version, &listed.sha256)?;
        self.spend(bytes.len())?;
        Ok(release)
    }
}

/// The real path, so that the swap happens beside the folder itself.
fn locate(env: &Path) -> Result<PathBuf> {
    if env.exists() {
        return fs::canonicalize(env).map_err(io_error(env));
    }
    let name = env.file_name().ok_or_else(|| no_name(env))?;
    let parent = match env.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    fs::create_dir_all(parent).map_err(io_error(parent))?;
    Ok(fs::canonicalize(parent)
        .map_err(io_error(parent))?
        .join(name))
}

fn no_name(env: &Path) -> Error {
    Error::Invalid(format!("{} cannot be an environment", env.display()))
}

/// Whether the folder may be replaced: it is absent, empty, or holds only
/// what this tool put there. Returns its lockfile, if it has one.
fn replaceable(env: &Path, layout: Layout) -> Result<Option<Lock>> {
    match fs::symlink_metadata(env) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(io_error(env)(e)),
        Ok(m) if !m.is_dir() => {
            return Err(Error::Refused(format!("{} is not a folder", env.display())));
        }
        Ok(_) => {}
    }
    let mut empty = true;
    for entry in fs::read_dir(env).map_err(io_error(env))? {
        let entry = entry.map_err(io_error(env))?;
        let file = entry.file_type().map_err(io_error(env))?.is_file();
        empty &= file && is_system_file(&entry.file_name().to_string_lossy());
    }
    if empty {
        return Ok(None);
    }
    let marker = env.join(LOCK);
    if !fs::symlink_metadata(&marker).is_ok_and(|m| m.is_file()) {
        return Err(Error::Refused(format!(
            "{} has files that this tool did not install. Name a new or empty folder",
            env.display()
        )));
    }
    let lock = read_lock(&marker)?;
    let foreign: Vec<_> = verify(env, layout)?
        .iter()
        .filter(|p| !matches!(p, Problem::Missing(_)))
        .take(10)
        .map(|p| format!("  {p}"))
        .collect();
    if foreign.is_empty() {
        return Ok(Some(lock));
    }
    Err(Error::Refused(format!(
        "{} would lose files that are not as installed. Move them away, then install again:\n{}",
        env.display(),
        foreign.join("\n")
    )))
}

fn work_dir(env: &Path) -> Result<PathBuf> {
    let name = env.file_name().ok_or_else(|| no_name(env))?;
    Ok(env.with_file_name(format!(".{}.nosewise-install", name.to_string_lossy())))
}

/// A folder beside the environment, on the same disk: `lock` admits one
/// install at a time, `new` is built, and `old` waits to be deleted.
struct Work {
    env: PathBuf,
    dir: PathBuf,
    _lock: File,
}

impl Work {
    fn begin(env: &Path) -> Result<Self> {
        let dir = work_dir(env)?;
        let busy = "another install into this folder is running";
        let marker = dir.join("lock");
        match fs::create_dir(&dir) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                // Ours has the lock file, or nothing if it was killed at once.
                let own = fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir())
                    && (marker.is_file()
                        || fs::read_dir(&dir).is_ok_and(|mut d| d.next().is_none()));
                if !own {
                    return Err(Error::Refused(format!("{} is in the way", dir.display())));
                }
            }
            Err(e) => return Err(io_error(&dir)(e)),
        }
        let file = lock(&marker, busy)?;
        // The one before us may have finished and removed the folder just now.
        if !marker.exists() {
            return Err(Error::Refused(busy.into()));
        }
        let work = Work {
            env: env.to_owned(),
            dir,
            _lock: file,
        };
        work.clear()?;
        Ok(work)
    }

    /// Puts an environment back that a killed install moved away, and deletes
    /// what is left of that install.
    fn clear(&self) -> Result<()> {
        let old = self.dir.join("old");
        if old.exists() && !self.env.exists() {
            fs::rename(&old, &self.env).map_err(io_error(&old))?;
        }
        for path in [old, self.dir.join("new")] {
            match fs::remove_dir_all(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    return Err(io_error(&path)(e));
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn swap(&self, new: &Path) -> Result<()> {
        if !self.env.exists() {
            return fs::rename(new, &self.env).map_err(io_error(&self.env));
        }
        if exchange(new, &self.env) {
            return Ok(());
        }
        // Two steps. A kill between them leaves the environment in `old`,
        // where the next install finds it.
        let old = self.dir.join("old");
        fs::rename(&self.env, &old).map_err(io_error(&self.env))?;
        fs::rename(new, &self.env).map_err(|e| {
            let _ = fs::rename(&old, &self.env);
            io_error(&self.env)(e)
        })
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        if self.clear().is_ok() {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }
}

/// Swaps two folders in one step, where the system and the disk can.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn exchange(a: &Path, b: &Path) -> bool {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    renameat_with(CWD, a, CWD, b, RenameFlags::EXCHANGE).is_ok()
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn exchange(_: &Path, _: &Path) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack::{pack, tests::source};
    use crate::registry::publish;
    use crate::registry::tests::serve_folder;
    use crate::resolve::tests::Node;

    const LAYOUT: Layout = |name| format!("lib/{}", name.folder());

    /// A registry with `acme/sky`, which needs `acme/wash`.
    struct World {
        root: tempfile::TempDir,
        runtime: Node,
    }

    impl World {
        fn new() -> Self {
            let world = World {
                root: tempfile::tempdir().unwrap(),
                runtime: Node::new("1.5.0"),
            };
            world.publish("acme/wash", "1.0.0", "");
            world.publish("acme/sky", "1.0.0", "\"acme/wash\" = \"^1\"");
            world
        }

        fn publish(&self, name: &str, version: &str, needs: &str) {
            let packed = pack(&source(&self.path("src"), name, version, needs)).unwrap();
            publish(&packed, &self.path("registry")).unwrap();
        }

        fn path(&self, name: &str) -> PathBuf {
            self.root.path().join(name)
        }

        fn registry(&self) -> String {
            self.path("registry").to_str().unwrap().into()
        }

        fn with<T>(&self, env: &str, run: impl FnOnce(Installer) -> T) -> T {
            run(Installer {
                env: &self.path(env),
                cache: &self.path("cache"),
                runtime: &self.runtime,
                layout: LAYOUT,
            })
        }

        fn install(&self, want: &str) -> Result<Installed> {
            self.with("env", |i| i.install(&want_of(want), &self.registry()))
        }

        fn locked(&self, env: &str, lock: Lock) -> Result<Installed> {
            self.with(env, |i| i.install_locked(lock, None))
        }
    }

    fn want_of(want: &str) -> BTreeMap<Name, VersionReq> {
        want.split(' ')
            .map(|n| (n.parse().unwrap(), VersionReq::STAR))
            .collect()
    }

    /// Every file and its text.
    fn tree(dir: &Path) -> BTreeMap<String, String> {
        let mut files = BTreeMap::new();
        let mut todo = vec![dir.to_owned()];
        while let Some(at) = todo.pop() {
            for entry in fs::read_dir(at).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    todo.push(path);
                } else {
                    let name = path.strip_prefix(dir).unwrap().to_str().unwrap();
                    files.insert(name.replace('\\', "/"), fs::read_to_string(&path).unwrap());
                }
            }
        }
        files
    }

    fn beside(world: &World) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(world.root.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn installs_a_package_and_what_it_needs() {
        let world = World::new();
        let done = world.install("acme/sky").unwrap();
        let env = world.path("env");
        assert_eq!(
            tree(&env).keys().collect::<Vec<_>>(),
            [
                "lib/acme-sky/main.x",
                "lib/acme-sky/part/same.x",
                "lib/acme-wash/main.x",
                "lib/acme-wash/part/same.x",
                "packages.lock",
                "releases/acme-sky.json",
                "releases/acme-wash.json",
            ]
        );
        assert_eq!(
            done.environment.load_list(LAYOUT).unwrap(),
            ["lib/base.x", "lib/acme-wash/main.x", "lib/acme-sky/main.x"]
        );
        assert_eq!(verify(&env, LAYOUT).unwrap(), []);
        assert_eq!(Environment::open(&env).unwrap(), done.environment);
        assert_eq!(beside(&world), ["cache", "env", "registry", "src"]);
    }

    #[test]
    fn the_lockfile_gives_the_same_files_offline() {
        let world = World::new();
        let url = serve_folder(world.path("registry"));
        world
            .with("env", |i| i.install(&want_of("acme/sky"), &url))
            .unwrap();
        // Newer releases, or none at all, make no difference to a lockfile.
        world.publish("acme/wash", "1.1.0", "");
        fs::remove_dir_all(world.path("registry")).unwrap();
        let lock = read_lock(&world.path("env/packages.lock")).unwrap();
        world.locked("env2", lock.clone()).unwrap();
        assert_eq!(tree(&world.path("env")), tree(&world.path("env2")));

        // A damaged or missing cache entry is refused, and nothing is made.
        for damage in ["damaged", ""] {
            let sha = Digest::of(b"shared by all");
            let entry = world.path("cache").join(sha.as_str());
            if damage.is_empty() {
                fs::remove_file(entry).unwrap();
            } else {
                fs::write(entry, damage).unwrap();
            }
            let e = world.locked("env3", lock.clone()).unwrap_err().to_string();
            assert!(e.contains("part/same.x") && e.contains("--offline"), "{e}");
            assert!(!world.path("env3").exists());
        }
    }

    #[test]
    fn a_new_install_replaces_the_old_one_whole() {
        let world = World::new();
        world.install("acme/sky").unwrap();
        world.publish("acme/wash", "1.1.0", "");
        let done = world.install("acme/wash").unwrap();
        assert_eq!(done.dropped, ["acme/sky".parse().unwrap()]);
        let env = world.path("env");
        assert!(!env.join("lib/acme-sky").exists());
        assert_eq!(tree(&env)["lib/acme-wash/main.x"], "acme/wash 1.1.0");
        assert_eq!(beside(&world), ["cache", "env", "registry", "src"]);
    }

    #[test]
    fn a_failed_install_leaves_the_old_one() {
        let world = World::new();
        world.install("acme/sky").unwrap();
        let before = tree(&world.path("env"));
        world.publish("acme/wash", "1.1.0", "");
        let blob = Digest::of(b"acme/wash 1.1.0");
        let blob = world.path("registry/blobs").join(blob.as_str());

        fs::write(&blob, "acme/wash 6.6.6").unwrap();
        let e = world.install("acme/sky").unwrap_err();
        assert!(matches!(e, Error::Changed { .. }), "{e}");
        fs::remove_file(&blob).unwrap();
        let e = world.install("acme/sky").unwrap_err();
        assert!(matches!(e, Error::Download { .. }), "{e}");

        assert_eq!(tree(&world.path("env")), before);
        assert_eq!(beside(&world), ["cache", "env", "registry", "src"]);
    }

    #[test]
    fn a_failed_swap_puts_the_old_one_back() {
        let world = World::new();
        world.install("acme/sky").unwrap();
        let env = locate(&world.path("env")).unwrap();
        let before = tree(&env);
        let work = Work::begin(&env).unwrap();
        assert!(work.swap(&work.dir.join("absent")).is_err());
        drop(work);
        assert_eq!(tree(&env), before);
        assert_eq!(beside(&world), ["cache", "env", "registry", "src"]);
    }

    #[test]
    fn an_interrupted_install_is_cleaned_up_by_the_next() {
        let world = World::new();
        world.install("acme/sky").unwrap();
        let before = tree(&world.path("env"));
        let work = world.path(".env.nosewise-install");

        // Killed while building.
        fs::create_dir_all(work.join("new/lib")).unwrap();
        fs::write(work.join("lock"), "").unwrap();
        world.install("acme/sky").unwrap();
        assert_eq!(tree(&world.path("env")), before);

        // Killed between the two steps, on a disk that cannot exchange folders.
        fs::create_dir_all(work.join("new/lib")).unwrap();
        fs::write(work.join("lock"), "").unwrap();
        fs::rename(world.path("env"), work.join("old")).unwrap();
        let e = Environment::open(&world.path("env")).unwrap_err();
        assert!(e.to_string().contains("interrupted"), "{e}");
        drop(Work::begin(&locate(&world.path("env")).unwrap()).unwrap());
        assert_eq!(tree(&world.path("env")), before);
        assert_eq!(beside(&world), ["cache", "env", "registry", "src"]);
    }

    #[test]
    fn one_install_at_a_time() {
        let world = World::new();
        let env = locate(&world.path("env")).unwrap();
        let _work = Work::begin(&env).unwrap();
        let e = world.install("acme/sky").unwrap_err().to_string();
        assert!(e.contains("another install"), "{e}");
    }

    #[test]
    fn foreign_files_are_never_deleted() {
        let world = World::new();
        let env = world.path("env");
        fs::create_dir(&env).unwrap();
        // An empty folder is free to use.
        world.install("acme/sky").unwrap();

        for path in ["mine.txt", "lib/acme-sky/mine.txt", "lib/mine"] {
            fs::write(env.join(path), "mine").unwrap();
            let e = world.install("acme/wash").unwrap_err().to_string();
            assert!(e.contains(path), "{e}");
            assert_eq!(fs::read_to_string(env.join(path)).unwrap(), "mine");
            fs::remove_file(env.join(path)).unwrap();
        }
        // Named like a file of the system, but a folder.
        let folder = env.join("lib/._mine");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("keep"), "mine").unwrap();
        let e = world.install("acme/wash").unwrap_err().to_string();
        assert!(e.contains("lib/._mine"), "{e}");
        assert_eq!(tree(&folder).len(), 1);
        fs::rename(&folder, world.path("mine")).unwrap();

        fs::write(env.join("lib/acme-sky/main.x"), "edited").unwrap();
        let e = world.install("acme/wash").unwrap_err().to_string();
        assert!(e.contains("changed: lib/acme-sky/main.x"), "{e}");

        for (name, file) in [("other", "mine.txt"), ("other2", ".DS_Store/mine")] {
            let file = world.path(name).join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(&file, "mine").unwrap();
            let e = world.with(name, |i| i.install(&want_of("acme/sky"), &world.registry()));
            assert!(e.unwrap_err().to_string().contains("did not install"));
            assert_eq!(tree(&world.path(name)).len(), 1);
        }

        let work = world.path(".new.nosewise-install");
        fs::create_dir(&work).unwrap();
        fs::write(work.join("mine.txt"), "mine").unwrap();
        let e = world.with("new", |i| {
            i.install(&want_of("acme/sky"), &world.registry())
        });
        assert!(e.unwrap_err().to_string().contains("in the way"));
        assert_eq!(tree(&work).len(), 1);
    }

    #[test]
    fn verify_finds_every_kind_of_damage() {
        let world = World::new();
        world.install("acme/sky").unwrap();
        let env = world.path("env");
        fs::write(env.join("lib/acme-sky/main.x"), "edited").unwrap();
        fs::remove_file(env.join("lib/acme-wash/main.x")).unwrap();
        fs::create_dir(env.join("lib/other")).unwrap();
        fs::write(env.join(".DS_Store"), "").unwrap();
        assert_eq!(
            verify(&env, LAYOUT).unwrap(),
            [
                Problem::Changed("lib/acme-sky/main.x".into()),
                Problem::Missing("lib/acme-wash/main.x".into()),
                Problem::Extra("lib/other".into()),
            ]
        );
        fs::write(env.join("releases/acme-sky.json"), "{}").unwrap();
        let problems = verify(&env, LAYOUT).unwrap();
        assert!(problems.contains(&Problem::Changed("releases/acme-sky.json".into())));
        assert!(Environment::open(&env).is_err());
    }

    #[test]
    fn missing_files_come_back() {
        let world = World::new();
        world.install("acme/sky").unwrap();
        let env = world.path("env");
        let before = tree(&env);
        // What is left if only the lockfile is kept in version control.
        fs::remove_dir_all(env.join("lib")).unwrap();
        fs::remove_dir_all(env.join("releases")).unwrap();
        let lock = read_lock(&env.join(LOCK)).unwrap();
        world.locked("env", lock).unwrap();
        assert_eq!(tree(&env), before);
    }

    #[cfg(unix)]
    #[test]
    fn links_in_an_environment_are_not_followed() {
        use std::os::unix::fs::symlink;
        let world = World::new();
        world.install("acme/sky").unwrap();
        let env = world.path("env");
        let outside = world.path("outside");
        fs::rename(env.join("lib/acme-sky"), &outside).unwrap();
        symlink(&outside, env.join("lib/acme-sky")).unwrap();
        let problems = verify(&env, LAYOUT).unwrap();
        assert!(problems.contains(&Problem::Extra("lib/acme-sky".into())));
        assert!(problems.contains(&Problem::Missing("lib/acme-sky/main.x".into())));
        world.install("acme/sky").unwrap_err();
        assert_eq!(tree(&outside).len(), 2);
    }

    #[test]
    fn a_changed_release_is_refused() {
        let world = World::new();
        world.install("acme/wash").unwrap();
        fs::remove_dir_all(world.path("registry")).unwrap();
        let dir = source(&world.path("src"), "acme/wash", "1.0.0", "");
        fs::write(dir.join("main.x"), "not the same").unwrap();
        publish(&pack(&dir).unwrap(), &world.path("registry")).unwrap();
        let e = world.install("acme/wash").unwrap_err().to_string();
        assert!(e.contains("changed acme/wash 1.0.0"), "{e}");
        let main = tree(&world.path("env"))["lib/acme-wash/main.x"].clone();
        assert_eq!(main, "acme/wash 1.0.0");
    }

    #[test]
    fn a_registry_cannot_pass_off_one_release_as_another() {
        let world = World::new();
        let index = world.path("registry/index/acme/wash.json");
        let text = fs::read_to_string(&index).unwrap();
        fs::write(&index, text.replace("1.0.0", "1.9.0")).unwrap();
        let e = world.install("acme/wash").unwrap_err().to_string();
        assert!(e.contains("is about acme/wash 1.0.0"), "{e}");
    }

    #[test]
    fn a_lockfile_is_checked_against_the_runtime_and_itself() {
        let mut world = World::new();
        let lock = world.install("acme/sky").unwrap().environment.lock;
        let refused = |world: &World, lock: &Lock, expect: &str| {
            let e = world.locked("env2", lock.clone()).unwrap_err().to_string();
            assert!(e.contains(expect), "{e}");
        };
        let mut less = lock.clone();
        less.packages.retain(|p| p.name.folder() == "acme-sky");
        refused(&world, &less, "asks for acme/wash ^1");
        let mut other = lock.clone();
        other.packages[0].version = "1.5.0".parse().unwrap();
        refused(&world, &other, "is about acme/wash 1.0.0");
        world.runtime = Node::new("0.9.0");
        refused(&world, &lock, "needs node >=1, have 0.9.0");
    }

    /// A runtime that already has whatever a test names.
    struct Full(Version, &'static str);

    impl Runtime for Full {
        fn name(&self) -> &str {
            "node"
        }
        fn version(&self) -> &Version {
            &self.0
        }
        fn built_in(&self, paths: &BTreeSet<String>) -> Result<BTreeSet<String>> {
            let own = ["lib/base.x", self.1];
            Ok(paths
                .iter()
                .filter(|p| own.contains(&p.as_str()))
                .cloned()
                .collect())
        }
    }

    #[test]
    fn a_package_cannot_replace_a_built_in_file() {
        let world = World::new();
        let runtime = Full(Version::new(1, 0, 0), "lib/acme-wash/main.x");
        let installer = Installer {
            env: &world.path("env"),
            cache: &world.path("cache"),
            runtime: &runtime,
            layout: LAYOUT,
        };
        let e = installer
            .install(&want_of("acme/wash"), &world.registry())
            .unwrap_err()
            .to_string();
        assert!(e.contains("lib/acme-wash/main.x is built into node"), "{e}");
        assert!(!world.path("env").exists());
    }
}
