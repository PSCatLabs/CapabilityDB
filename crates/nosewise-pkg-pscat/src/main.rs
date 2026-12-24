use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail, ensure};
use clap::{Args, Parser, Subcommand};
use nosewise_core::collection::printable;
use nosewise_pkg::Name;
use nosewise_pkg::install::{Environment, Installed, Installer, LOCK, read_lock, verify};
use nosewise_pkg::pack::{Packed, pack};
use nosewise_pkg::registry::{Published, Registry, publish};
use nosewise_pkg::resolve::unfit;
use nosewise_pkg_pscat::{LAYOUT, NAME, Pscat, prelude, run_command};
use semver::VersionReq;

/// Package manager for PSCat libraries. No file of a package is ever run.
#[derive(Parser)]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    command: Task,
}

#[derive(Subcommand)]
enum Task {
    /// Check a source folder and show what its release would hold.
    Pack {
        source: PathBuf,
        /// Write the release document to this file.
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Also check the package against this pscat program.
        #[arg(long)]
        pscat: Option<PathBuf>,
    },
    /// Add a source folder to a registry folder. A release never changes.
    Publish {
        source: PathBuf,
        /// A registry folder. It is made if it is absent or empty.
        #[arg(long)]
        registry: PathBuf,
    },
    /// Make an environment hold exactly the named packages and what they need.
    Install(Install),
    /// Compare every file of an environment with its hash.
    Verify {
        #[arg(long)]
        env: PathBuf,
    },
    /// Show the packages of an environment, in load order.
    List {
        #[arg(long)]
        env: PathBuf,
    },
    /// Print the PostScript lines that load an environment.
    Prelude {
        #[arg(long)]
        env: PathBuf,
    },
}

#[derive(Args)]
struct Install {
    /// `namespace/name` or `namespace/name@requirement`, such as `acme/wash@^1.2`.
    #[arg(required_unless_present = "locked", conflicts_with = "locked", value_parser = package)]
    packages: Vec<(Name, VersionReq)>,
    /// The folder to install into.
    #[arg(long)]
    env: PathBuf,
    /// A folder or an https address. With --locked, the lockfile's own if left out.
    #[arg(long, required_unless_present = "locked")]
    registry: Option<String>,
    /// Install what a lockfile says, without choosing versions.
    #[arg(long)]
    locked: bool,
    /// The lockfile. The environment's own packages.lock if left out.
    #[arg(long, requires = "locked")]
    lock: Option<PathBuf>,
    /// Use only the cache.
    #[arg(long, requires = "locked", conflicts_with = "registry")]
    offline: bool,
    /// Downloaded files. A folder for this user if left out.
    #[arg(long)]
    cache: Option<PathBuf>,
    /// The pscat program that will run the packages.
    #[arg(long, default_value = NAME)]
    pscat: PathBuf,
}

fn package(s: &str) -> Result<(Name, VersionReq)> {
    let (name, req) = s.split_once('@').unwrap_or((s, "*"));
    let req = VersionReq::parse(req).with_context(|| format!("the requirement {req:?}"))?;
    Ok((name.parse()?, req))
}

fn main() -> ExitCode {
    match run(Cli::parse().command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Error: {}", printable(&format!("{e:?}")));
            ExitCode::FAILURE
        }
    }
}

fn run(command: Task) -> Result<()> {
    match command {
        Task::Pack {
            source,
            output,
            pscat,
        } => {
            let packed = checked(&source)?;
            let label = packed.release.label();
            if let Some(pscat) = pscat
                && let Some(why) = unfit(&packed.release.package, &Pscat::find(&pscat)?)?
            {
                bail!("{label} {why}");
            }
            for f in &packed.release.files {
                println!("{:>10}  {}", f.size, f.path);
            }
            println!("{label}  release {}", packed.sha256);
            if let Some(path) = output {
                fs::write(&path, &packed.bytes).with_context(|| path.display().to_string())?;
            }
        }
        Task::Publish { source, registry } => {
            let packed = checked(&source)?;
            let label = packed.release.label();
            match publish(&packed, &registry)? {
                Published::New => println!("published {label}"),
                Published::Unchanged => println!("{label} is already there, unchanged"),
            }
        }
        Task::Install(options) => {
            let (env, pscat) = (options.env.clone(), options.pscat.clone());
            let done = install(options)?;
            show(&done.environment);
            for name in &done.dropped {
                println!("removed {name}");
            }
            let env = fs::canonicalize(&env).with_context(|| env.display().to_string())?;
            println!("\nrun a program with this environment:");
            println!("{} program.ps", run_command(&env, &pscat));
            println!("\nlines that load the packages:");
            print!("{}", prelude(&done.environment.load_list(LAYOUT)?));
        }
        Task::Verify { env } => {
            let problems = verify(&env, LAYOUT)?;
            for p in &problems {
                println!("{p}");
            }
            ensure!(problems.is_empty(), "{} is not as installed", env.display());
            println!("ok");
        }
        Task::List { env } => show(&Environment::open(&env)?),
        Task::Prelude { env } => {
            print!("{}", prelude(&Environment::open(&env)?.load_list(LAYOUT)?));
        }
    }
    Ok(())
}

fn checked(source: &Path) -> Result<Packed> {
    let packed = pack(source)?;
    ensure!(
        packed.release.package.runtime.contains_key(NAME),
        "[runtime] in package.toml has to name {NAME}"
    );
    Ok(packed)
}

fn install(options: Install) -> Result<Installed> {
    let pscat = Pscat::find(&options.pscat)?;
    let cache = match options.cache {
        Some(cache) => cache,
        None => default_cache().context("no home folder is set; name a folder with --cache")?,
    };
    let installer = Installer {
        env: &options.env,
        cache: &cache,
        runtime: &pscat,
        layout: LAYOUT,
    };
    if options.locked {
        let path = options.lock.unwrap_or_else(|| options.env.join(LOCK));
        let lock = read_lock(&path)?;
        let registry = if options.offline {
            None
        } else {
            let location = options.registry.as_ref().unwrap_or(&lock.registry);
            Some(Registry::open(location)?)
        };
        return Ok(installer.install_locked(lock, registry)?);
    }
    let mut requested = BTreeMap::new();
    for (name, req) in options.packages {
        ensure!(
            requested.insert(name.clone(), req).is_none(),
            "{name} is named twice"
        );
    }
    let registry = options.registry.context("--registry is missing")?;
    Ok(installer.install(&requested, &registry)?)
}

fn show(environment: &Environment) {
    for p in &environment.packages {
        let summary = printable(&p.release.package.summary);
        println!("{}  {summary}", p.release.label());
    }
}

fn default_cache() -> Option<PathBuf> {
    let var = |name| {
        let path = PathBuf::from(std::env::var_os(name)?);
        path.is_absolute().then_some(path)
    };
    let base = if cfg!(windows) {
        var("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|h| h.join("Library/Caches"))
    } else {
        var("XDG_CACHE_HOME").or_else(|| var("HOME").map(|h| h.join(".cache")))
    };
    base.map(|b| b.join("nosewise-pkg"))
}
