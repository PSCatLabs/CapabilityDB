//! What PSCat adds to the generic package layer: how to ask it for its version
//! and its built-in files, where it looks for a package, and how to run it.
//!
//! No file of a package is ever run. The one program given to `pscat` is ours
//! and only asks whether names exist.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use nosewise_pkg::model::check_path;
use nosewise_pkg::{Error, Layout, Result, Runtime};
use semver::Version;

pub const NAME: &str = "pscat";

/// `(lib/acme-wash/main.ps) run` finds this folder through `PSCAT_HOME`.
pub const LAYOUT: Layout = |name| format!("lib/{}", name.folder());

/// An installed `pscat`.
#[derive(Debug)]
pub struct Pscat {
    command: PathBuf,
    version: Version,
    /// Answers so far, because the resolver asks about one file many times.
    built_in: RefCell<HashMap<String, bool>>,
}

impl Pscat {
    /// Asks the program for its version.
    pub fn find(command: &Path) -> Result<Self> {
        let failed = |why: &str| {
            Error::Refused(format!(
                "{} --version: {why}. Name a pscat program with --pscat",
                command.display()
            ))
        };
        let output = Command::new(command)
            .arg("--version")
            .stdin(Stdio::null())
            .output()
            .map_err(|e| failed(&e.to_string()))?;
        let version = parse_version(&String::from_utf8_lossy(&output.stdout))
            .ok_or_else(|| failed("the answer is not `pscat X.Y.Z`"))?;
        Ok(Pscat {
            command: command.to_owned(),
            version,
            built_in: RefCell::default(),
        })
    }

    /// With `--confine-reads`, `status` sees only files compiled into the program.
    fn ask(&self, paths: &[&String]) -> Result<Vec<bool>> {
        let mut program = String::new();
        for path in paths {
            // The names go into a program, so they must be plain.
            check_path(path)?;
            program.push_str(&format!(
                "({path}) status {{pop pop pop pop (yes) =}} {{(no) =}} ifelse\n"
            ));
        }
        let failed = |why: &str| {
            Error::Refused(format!(
                "cannot ask {} for its built-in files: {why}",
                self.command.display()
            ))
        };
        let mut child = Command::new(&self.command)
            .args(["--headless", "--confine-reads", "--max-time", "30", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| failed(&e.to_string()))?;
        let mut stdin = child.stdin.take().expect("piped above");
        // From a thread, so that neither side waits for the other. If it fails,
        // answers are missing.
        let writer = std::thread::spawn(move || stdin.write_all(program.as_bytes()));
        let output = child
            .wait_with_output()
            .map_err(|e| failed(&e.to_string()))?;
        let _ = writer.join();
        let answers: Vec<bool> = String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|l| match l {
                "yes" => Some(true),
                "no" => Some(false),
                _ => None,
            })
            .collect();
        if answers.len() == paths.len() {
            Ok(answers)
        } else {
            let (got, asked) = (answers.len(), paths.len());
            Err(failed(&format!("{got} answers to {asked} questions")))
        }
    }
}

impl Runtime for Pscat {
    fn name(&self) -> &str {
        NAME
    }

    fn version(&self) -> &Version {
        &self.version
    }

    fn built_in(&self, paths: &BTreeSet<String>) -> Result<BTreeSet<String>> {
        let mut known = self.built_in.borrow_mut();
        let new: Vec<_> = paths.iter().filter(|p| !known.contains_key(*p)).collect();
        if !new.is_empty() {
            for (path, answer) in new.iter().zip(self.ask(&new)?) {
                known.insert((*path).clone(), answer);
            }
        }
        Ok(paths.iter().filter(|p| known[*p]).cloned().collect())
    }
}

fn parse_version(output: &str) -> Option<Version> {
    let version = output.trim().strip_prefix("pscat ")?;
    Version::parse(version).ok()
}

/// The lines that load every package of an environment.
pub fn prelude(load_list: &[String]) -> String {
    load_list.iter().map(|p| format!("({p}) run\n")).collect()
}

/// The command that runs a program with an environment. Reads are limited to
/// it, so a `lib/` in the current folder cannot replace a built-in file.
pub fn run_command(env: &Path, pscat: &Path) -> String {
    let env = quote(&env.to_string_lossy());
    let pscat = quote(&pscat.to_string_lossy());
    format!("PSCAT_HOME={env} {pscat} --read-root {env}")
}

/// For a POSIX shell.
fn quote(s: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-+@:,".contains(c);
    if !s.is_empty() && s.chars().all(plain) {
        s.to_owned()
    } else {
        format!("'{}'", s.replace('\'', r"'\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_read_strictly() {
        let v = |s| parse_version(s).map(|v| v.to_string());
        assert_eq!(v("pscat 0.8.0\n").unwrap(), "0.8.0");
        assert_eq!(v("pscat 0.9.0-rc.1\n").unwrap(), "0.9.0-rc.1");
        for bad in ["", "pscat", "0.8.0", "pscat 0.8", "Python 3.12.1"] {
            assert_eq!(v(bad), None, "{bad}");
        }
    }

    #[test]
    fn commands_survive_odd_folders() {
        assert_eq!(
            run_command(Path::new("/a/env"), Path::new("pscat")),
            "PSCAT_HOME=/a/env pscat --read-root /a/env"
        );
        assert_eq!(quote("/it's $HOME"), r"'/it'\''s $HOME'");
    }

    #[test]
    fn a_program_that_is_not_there_is_explained() {
        let e = Pscat::find(Path::new("/no/such/program")).unwrap_err();
        assert!(e.to_string().contains("--pscat"), "{e}");
    }

    #[test]
    #[ignore = "needs NOSEWISE_PSCAT, the path of a pscat program"]
    fn a_real_pscat_knows_its_own_files() {
        let command = std::env::var_os("NOSEWISE_PSCAT").expect("NOSEWISE_PSCAT");
        let pscat = Pscat::find(Path::new(&command)).unwrap();
        let own = ["lib/artkit.ps", "lib/paintkit.ps", "lib/fonts/neon.ps"];
        let not = ["lib/acme-wash/main.ps", "lib/fonts", "artkit.ps"];
        let paths = own.iter().chain(&not).map(|p| p.to_string()).collect();
        let own: BTreeSet<_> = own.iter().map(|p| p.to_string()).collect();
        assert_eq!(pscat.built_in(&paths).unwrap(), own);
        // More than a pipe holds.
        let many = (0..4000)
            .map(|i| format!("lib/{}/{i}.ps", "x".repeat(150)))
            .collect();
        assert!(pscat.built_in(&many).unwrap().is_empty());
    }
}
