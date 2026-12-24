//! The commands, with a stand-in for pscat. The ignored tests use a real one.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// Says it is 0.8.0 and has `lib/artkit.ps` and `lib/paintkit.ps`.
const STAND_IN: &str = r#"#!/bin/sh
if [ "$1" = --version ]; then echo "pscat 0.8.0"; exit; fi
while read -r name rest; do
    case "$name" in
        "(lib/artkit.ps)" | "(lib/paintkit.ps)") echo yes ;;
        *) echo no ;;
    esac
done
"#;

struct World {
    root: tempfile::TempDir,
    pscat: PathBuf,
}

impl World {
    fn new(pscat: Option<PathBuf>) -> Self {
        let root = tempfile::tempdir().unwrap();
        let stand_in = root.path().join("pscat");
        fs::write(&stand_in, STAND_IN).unwrap();
        fs::set_permissions(&stand_in, fs::Permissions::from_mode(0o755)).unwrap();
        World {
            root,
            pscat: pscat.unwrap_or(stand_in),
        }
    }

    /// `{}` in an argument is the test's folder.
    fn run(&self, line: &str) -> Output {
        let root = self.root.path().to_str().unwrap();
        let args = line.split(' ').map(|a| a.replace("{}", root));
        let mut command = Command::new(env!("CARGO_BIN_EXE_nosewise-pkg-pscat"));
        command.args(args).current_dir(root);
        if line.starts_with("install") {
            command.args(["--pscat".as_ref(), self.pscat.as_os_str()]);
            command.args(["--cache", &format!("{root}/cache")]);
        }
        command.output().unwrap()
    }

    fn ok(&self, line: &str) -> String {
        let output = self.run(line);
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{line}: {error}");
        String::from_utf8(output.stdout).unwrap()
    }

    fn refused(&self, line: &str, expect: &str) {
        let output = self.run(line);
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{line} went through");
        assert!(error.contains(expect), "{line}: {error}");
    }

    fn source(&self, folder: &str, version: &str, more: &str) {
        let dir = self.root.path().join(folder);
        fs::create_dir_all(&dir).unwrap();
        let manifest = format!(
            "format = \"nosewise-package/1\"\nname = \"acme/{folder}\"\nversion = \"{version}\"\n\
             license = \"MIT\"\nsummary = \"A test.\"\nentry = \"main.ps\"\n{more}\n"
        );
        fs::write(dir.join("package.toml"), manifest).unwrap();
        fs::write(dir.join("main.ps"), format!("% {folder} {version}\n")).unwrap();
    }
}

#[test]
fn from_source_to_a_verified_environment() {
    let world = World::new(None);
    world.source(
        "wash",
        "1.0.0",
        "provided = [\"lib/artkit.ps\"]\n[runtime]\npscat = \">=0.7.1\"",
    );
    world.source(
        "sky",
        "1.0.0",
        "[runtime]\npscat = \"*\"\n[dependencies]\n\"acme/wash\" = \"^1\"",
    );
    let packed = world.ok("pack wash --output release.json --pscat {}/pscat");
    assert!(packed.contains("main.ps") && packed.contains("acme/wash 1.0.0"));
    assert!(world.root.path().join("release.json").exists());
    world.ok("publish wash --registry registry");
    world.ok("publish sky --registry registry");

    let shown = world.ok("install acme/sky@^1 --registry registry --env env");
    let env = fs::canonicalize(world.root.path().join("env")).unwrap();
    let env = env.display();
    let pscat = world.pscat.display();
    let command = format!("PSCAT_HOME={env} {pscat} --read-root {env} program.ps");
    assert!(shown.contains(&command), "{shown}");
    let prelude = world.ok("prelude --env env");
    assert_eq!(
        prelude,
        "(lib/artkit.ps) run\n(lib/acme-wash/main.ps) run\n(lib/acme-sky/main.ps) run\n"
    );
    assert!(shown.ends_with(&prelude));
    assert!(world.ok("list --env env").starts_with("acme/wash 1.0.0"));
    assert_eq!(world.ok("verify --env env"), "ok\n");

    fs::remove_dir_all(world.root.path().join("registry")).unwrap();
    world.ok("install --locked --offline --env again --lock env/packages.lock");
    assert_eq!(
        fs::read(world.root.path().join("again/packages.lock")).unwrap(),
        fs::read(world.root.path().join("env/packages.lock")).unwrap()
    );

    fs::write(world.root.path().join("env/lib/acme-sky/main.ps"), "").unwrap();
    let output = world.run("verify --env env");
    assert!(!output.status.success());
    let shown = String::from_utf8(output.stdout).unwrap();
    assert_eq!(shown, "changed: lib/acme-sky/main.ps\n");
}

/// The format refuses control characters, but not those that reorder a line.
#[test]
fn untrusted_text_cannot_drive_a_terminal() {
    let world = World::new(None);
    world.source("wash", "1.0.0", "[runtime]\npscat = \"*\"");
    let manifest = world.root.path().join("wash/package.toml");
    let text = fs::read_to_string(&manifest).unwrap();
    fs::write(&manifest, text.replace("A test.", "A \u{202e}test.")).unwrap();
    world.ok("publish wash --registry registry");
    let shown = world.ok("install acme/wash --registry registry --env env");
    let line = "acme/wash 1.0.0  A \u{fffd}test.\n";
    assert!(shown.starts_with(line), "{shown:?}");
    assert_eq!(world.ok("list --env env"), line);

    // The name of a file on the disk.
    fs::write(world.root.path().join("env/lib/a\u{1b}[2J"), "").unwrap();
    let shown = String::from_utf8(world.run("verify --env env").stdout).unwrap();
    assert!(
        shown.contains("lib/a") && !shown.contains('\u{1b}'),
        "{shown:?}"
    );

    // An error that quotes the manifest.
    fs::write(&manifest, "\u{202e}name = = 1\u{1b}[2J").unwrap();
    let error = String::from_utf8(world.run("pack wash").stderr).unwrap();
    assert!(error.contains("\u{fffd}name"), "{error:?}");
    assert!(!error.contains(['\u{1b}', '\u{202e}']), "{error:?}");
}

#[test]
fn what_cannot_work_is_refused() {
    let world = World::new(None);
    world.source("new", "1.0.0", "[runtime]\npscat = \">=0.9\"");
    world.source(
        "lib",
        "1.0.0",
        "provided = [\"lib/oop.ps\"]\n[runtime]\npscat = \"*\"",
    );
    world.source("other", "1.0.0", "[runtime]\nnode = \"*\"");
    for name in ["new", "lib"] {
        world.ok(&format!("publish {name} --registry registry"));
    }
    let to = "--registry registry --env env";
    world.refused("publish other --registry registry", "has to name pscat");
    world.refused("pack new --pscat {}/pscat", "needs pscat >=0.9, have 0.8.0");
    world.refused(&format!("install acme/new {to}"), "have 0.8.0");
    world.refused(&format!("install acme/lib {to}"), "needs lib/oop.ps");
    world.refused(&format!("install acme/none {to}"), "not in the registry");
    world.refused(&format!("install nonsense {to}"), "namespace/name");
    world.refused(&format!("install acme/new acme/new {to}"), "twice");
    world.refused("install --offline --env env", "--locked");
    world.refused("install --locked --env env", "no lockfile");
    assert!(!world.root.path().join("env").exists());
}

fn real_pscat() -> PathBuf {
    std::env::var_os("NOSEWISE_PSCAT")
        .expect("NOSEWISE_PSCAT")
        .into()
}

/// The two packages in `examples/packages`, from source to picture.
#[test]
#[ignore = "needs NOSEWISE_PSCAT, the path of a pscat 0.8 program"]
fn the_example_packages_install_and_render() {
    let world = World::new(Some(real_pscat()));
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/packages");
    for name in ["water", "lake"] {
        let source = examples.join(name);
        assert!(!source.to_str().unwrap().contains(' '), "a test limit");
        world.ok(&format!("publish {} --registry registry", source.display()));
    }
    world.ok("install demo/lake --registry registry --env env");
    assert_eq!(world.ok("verify --env env"), "ok\n");
    let prelude = world.ok("prelude --env env");
    assert_eq!(
        prelude,
        "(lib/artkit.ps) run\n(lib/paintkit.ps) run\n\
         (lib/demo-water/water.ps) run\n(lib/demo-lake/lake.ps) run\n"
    );

    let env = fs::canonicalize(world.root.path().join("env")).unwrap();
    let empty = world.root.path().join("empty");
    fs::create_dir(&empty).unwrap();
    let png = world.root.path().join("lake.png");
    let pscat = |args: &[&str]| {
        let output = Command::new(&world.pscat)
            .current_dir(&empty)
            .env_remove("PSCAT_LIB")
            .env("PSCAT_HOME", &env)
            .arg("--read-root")
            .arg(&env)
            .args(args)
            .output()
            .unwrap();
        let shown = [output.stdout, output.stderr].concat();
        let shown = String::from_utf8_lossy(&shown).into_owned();
        assert!(output.status.success(), "{shown}");
        shown
    };
    let example = env.join("lib/demo-lake/examples/four-hours.ps");
    let size = ["--page", "840x660", "--dpi", "68", "--lint", "--png"];
    let paths = [png.to_str().unwrap(), example.to_str().unwrap()];
    let shown = pscat(&[&size[..], &paths].concat());
    assert!(shown.contains("lint: clean"), "{shown}");
    assert!(fs::metadata(&png).unwrap().len() > 50_000);
    // What `prelude` prints is enough to load everything.
    let loaded = pscat(&["-e", &format!("{prelude} /lake-scene where =")]);
    assert!(loaded.contains("true"), "{loaded}");
}
