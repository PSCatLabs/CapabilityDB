//! From a source folder to a release.

use std::fs::{self, File};
use std::path::{Path, PathBuf};

use crate::blobs::{open, read_capped};
use crate::model::{
    FileEntry, MAX_FILE_BYTES, MAX_FILES, MAX_MANIFEST_BYTES, MAX_RELEASE_BYTES, Manifest,
    RELEASE_FORMAT, check, check_path, to_json,
};
use crate::{Digest, Error, Release, Result, io_error};

pub const MANIFEST: &str = "package.toml";

/// A checked source folder.
#[derive(Debug)]
pub struct Packed {
    pub source: PathBuf,
    pub release: Release,
    /// The release document.
    pub bytes: Vec<u8>,
    pub sha256: Digest,
}

/// Reads `package.toml` and lists every other file, except those whose name
/// starts with a dot. Links are refused, so nothing outside is read.
pub fn pack(source: &Path) -> Result<Packed> {
    let path = source.join(MANIFEST);
    let within = |e: Error| match e {
        Error::Invalid(m) => Error::Invalid(format!("{}: {m}", path.display())),
        e => e,
    };
    let link = fs::symlink_metadata(&path).is_ok_and(|m| m.is_symlink());
    check(!link, || format!("{} is a link", path.display()))?;
    let input = open(&path)?.ok_or_else(|| {
        Error::Invalid(format!(
            "{} is missing: every package needs one",
            path.display()
        ))
    })?;
    let bytes = read_capped(input, MAX_MANIFEST_BYTES)
        .map_err(io_error(&path))?
        .ok_or_else(|| {
            within(Error::Invalid(format!(
                "it is over {MAX_MANIFEST_BYTES} bytes"
            )))
        })?;
    let text = String::from_utf8(bytes).map_err(|e| within(Error::Invalid(e.to_string())))?;
    let package = Manifest::read(&text).map_err(within)?;

    let mut files = Vec::new();
    walk(source, "", &mut files)?;
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let release = Release {
        format: RELEASE_FORMAT.into(),
        package,
        files,
    };
    release.validate().map_err(within)?;
    let bytes = to_json(&release);
    check(bytes.len() as u64 <= MAX_RELEASE_BYTES, || {
        format!("the release document is over {MAX_RELEASE_BYTES} bytes")
    })?;
    Ok(Packed {
        source: source.to_owned(),
        release,
        sha256: Digest::of(&bytes),
        bytes,
    })
}

fn walk(dir: &Path, prefix: &str, files: &mut Vec<FileEntry>) -> Result<()> {
    for entry in fs::read_dir(dir).map_err(io_error(dir))? {
        let entry = entry.map_err(io_error(dir))?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') || (prefix.is_empty() && name == MANIFEST) {
            continue;
        }
        let path = format!("{prefix}{name}");
        check_path(&path)?;
        let on_disk = entry.path();
        // Of the entry itself, not of what a link leads to.
        let kind = entry.file_type().map_err(io_error(&on_disk))?;
        if kind.is_dir() {
            walk(&on_disk, &format!("{path}/"), files)?;
        } else if kind.is_file() {
            check(files.len() < MAX_FILES, || {
                format!("{} has over {MAX_FILES} files", dir.display())
            })?;
            let bytes = File::open(&on_disk)
                .and_then(|f| read_capped(f, MAX_FILE_BYTES))
                .map_err(io_error(&on_disk))?
                .ok_or_else(|| Error::Invalid(format!("{path} is over {MAX_FILE_BYTES} bytes")))?;
            files.push(FileEntry {
                path,
                size: bytes.len() as u64,
                sha256: Digest::of(&bytes),
            });
        } else {
            return Err(Error::Invalid(format!(
                "{path} is a link or a special file: a package holds only plain files"
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Writes a small package. `needs` is TOML after the `[dependencies]` line.
    pub fn source(dir: &Path, name: &str, version: &str, needs: &str) -> PathBuf {
        let folder = dir.join(format!("{}-{version}", name.replace('/', "-")));
        fs::create_dir_all(folder.join("part")).unwrap();
        let manifest = format!(
            "format = \"nosewise-package/1\"\nname = \"{name}\"\nversion = \"{version}\"\n\
             license = \"MIT\"\nsummary = \"A test.\"\nentry = \"main.x\"\n\
             provided = [\"lib/base.x\"]\n[runtime]\nnode = \">=1\"\n\
             [dependencies]\n{needs}\n"
        );
        fs::write(folder.join(MANIFEST), manifest).unwrap();
        fs::write(folder.join("main.x"), format!("{name} {version}")).unwrap();
        fs::write(folder.join("part/same.x"), "shared by all").unwrap();
        folder
    }

    #[test]
    fn packing_is_repeatable_and_leaves_out_dot_files() {
        let root = tempfile::tempdir().unwrap();
        let dir = source(root.path(), "acme/wash", "1.0.0", "");
        fs::write(dir.join(".env"), "SECRET").unwrap();
        fs::create_dir(dir.join(".git")).unwrap();
        fs::write(dir.join(".git/config"), "x").unwrap();
        let packed = pack(&dir).unwrap();
        let paths: Vec<_> = packed.release.files.iter().map(|f| &f.path).collect();
        assert_eq!(paths, ["main.x", "part/same.x"]);
        assert_eq!(Release::read(&packed.bytes).unwrap(), packed.release);
        assert_eq!(pack(&dir).unwrap().sha256, packed.sha256);
    }

    #[cfg(unix)]
    #[test]
    fn links_are_not_followed() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("out")).unwrap();
        fs::write(root.path().join("out/secret"), "s").unwrap();
        for target in ["../out/secret", "../out", "../nowhere"] {
            let dir = source(root.path(), "acme/wash", "1.0.0", "");
            symlink(target, dir.join("link")).unwrap();
            let e = pack(&dir).unwrap_err().to_string();
            assert!(e.contains("link is a link"), "{e}");
            fs::remove_file(dir.join("link")).unwrap();
        }
        let dir = source(root.path(), "acme/wash", "1.0.0", "");
        fs::rename(dir.join(MANIFEST), root.path().join("out/m")).unwrap();
        symlink("../out/m", dir.join(MANIFEST)).unwrap();
        assert!(pack(&dir).unwrap_err().to_string().contains("is a link"));
    }

    #[test]
    fn a_bad_folder_says_what_to_fix() {
        let root = tempfile::tempdir().unwrap();
        let e = pack(root.path()).unwrap_err().to_string();
        assert!(e.contains("package.toml is missing"), "{e}");
        let dir = source(root.path(), "acme/wash", "1.0.0", "");
        fs::write(dir.join("with space"), "").unwrap();
        assert!(pack(&dir).unwrap_err().to_string().contains("with space"));
        fs::remove_file(dir.join("with space")).unwrap();
        fs::remove_file(dir.join("main.x")).unwrap();
        assert!(pack(&dir).unwrap_err().to_string().contains("entry main.x"));
    }
}
