//! Files stored by their hash: the cache, and the `blobs/` of a registry.

use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest as _, Sha256};

use crate::{Digest, Error, Result, io_error};

#[derive(Debug)]
pub struct Blobs {
    dir: PathBuf,
}

impl Blobs {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Blobs { dir: dir.into() }
    }

    /// The bytes, or `None` if they are absent, too long or damaged.
    pub fn read(&self, sha256: &Digest, max: u64) -> Result<Option<Vec<u8>>> {
        read_hashed(&self.path(sha256), sha256, max)
    }

    /// Whether the file is there and undamaged.
    pub fn holds(&self, sha256: &Digest, size: u64) -> Result<bool> {
        matches(&self.path(sha256), sha256, size)
    }

    /// Stores a file, which appears only once it is complete and checked.
    pub fn put(&self, what: &str, sha256: &Digest, size: u64, input: impl Read) -> Result<()> {
        fs::create_dir_all(&self.dir).map_err(io_error(&self.dir))?;
        let mut temp = tempfile::Builder::new()
            .prefix(".new-")
            .tempfile_in(&self.dir)
            .map_err(io_error(&self.dir))?;
        copy_checked(input, temp.as_file_mut(), what, sha256, size).map_err(|e| match e {
            Copy::Changed(e) => e,
            Copy::Read(e) => Error::Download {
                what: what.into(),
                reason: e.to_string(),
            },
            Copy::Write(e) => io_error(&self.dir)(e),
        })?;
        make_readable(temp.as_file()).map_err(io_error(&self.dir))?;
        let path = self.path(sha256);
        temp.persist(&path).map_err(|e| io_error(&path)(e.error))?;
        Ok(())
    }

    /// Copies a file out, checking it again on the way.
    pub fn copy_to(&self, what: &str, sha256: &Digest, size: u64, to: &Path) -> Result<()> {
        let path = self.path(sha256);
        let input = File::open(&path).map_err(io_error(&path))?;
        let mut output = File::create_new(to).map_err(io_error(to))?;
        copy_checked(input, &mut output, what, sha256, size).map_err(|e| match e {
            Copy::Changed(e) => e,
            Copy::Read(e) => io_error(&path)(e),
            Copy::Write(e) => io_error(to)(e),
        })
    }

    fn path(&self, sha256: &Digest) -> PathBuf {
        self.dir.join(sha256.as_str())
    }
}

/// A private temporary file becomes an ordinary one: a registry folder is
/// often served by another user.
pub(crate) fn make_readable(file: &File) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o644))?;
    }
    let _ = file;
    Ok(())
}

/// Opens a regular file; `None` if there is nothing by that name.
pub(crate) fn open(path: &Path) -> Result<Option<File>> {
    // Asked first, because opening a pipe could wait for ever.
    match fs::metadata(path) {
        Ok(m) if m.is_file() => File::open(path).map(Some).map_err(io_error(path)),
        Ok(_) => Err(Error::Invalid(format!("{} is not a file", path.display()))),
        Err(e) if std::matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            Ok(None)
        }
        Err(e) => Err(io_error(path)(e)),
    }
}

/// The bytes of a file, or `None` if it is absent, too long or another one.
pub(crate) fn read_hashed(path: &Path, sha256: &Digest, max: u64) -> Result<Option<Vec<u8>>> {
    let Some(input) = open(path)? else {
        return Ok(None);
    };
    let bytes = read_capped(input, max).map_err(io_error(path))?;
    Ok(bytes.filter(|b| Digest::of(b) == *sha256))
}

/// Whether the file is there with this size and hash.
pub(crate) fn matches(path: &Path, sha256: &Digest, size: u64) -> Result<bool> {
    let Some(input) = open(path)? else {
        return Ok(false);
    };
    match copy_checked(input, &mut std::io::sink(), "", sha256, size) {
        Ok(()) => Ok(true),
        Err(Copy::Changed(_)) => Ok(false),
        Err(Copy::Read(e) | Copy::Write(e)) => Err(io_error(path)(e)),
    }
}

/// Everything, or `None` if it is longer than `max`.
pub(crate) fn read_capped(input: impl Read, max: u64) -> std::io::Result<Option<Vec<u8>>> {
    let mut bytes = Vec::new();
    input.take(max + 1).read_to_end(&mut bytes)?;
    Ok((bytes.len() as u64 <= max).then_some(bytes))
}

enum Copy {
    Changed(Error),
    Read(std::io::Error),
    Write(std::io::Error),
}

/// Copies at most `size` bytes, hashing on the way.
fn copy_checked(
    mut input: impl Read,
    output: &mut impl Write,
    what: &str,
    sha256: &Digest,
    size: u64,
) -> Result<(), Copy> {
    let changed = |reason: String| {
        Copy::Changed(Error::Changed {
            what: what.into(),
            reason,
            expected: sha256.clone(),
        })
    };
    let mut hash = Sha256::new();
    let mut copied = 0;
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let n = match input.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(Copy::Read(e)),
        };
        copied += n as u64;
        if copied > size {
            return Err(changed(format!("it is longer than {size} bytes")));
        }
        hash.update(&buffer[..n]);
        output.write_all(&buffer[..n]).map_err(Copy::Write)?;
    }
    if copied != size {
        return Err(changed(format!("it has {copied} bytes, not {size}")));
    }
    let found = Digest::finish(hash);
    if found != *sha256 {
        return Err(changed(format!("its SHA-256 is {found}")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_promised_bytes_are_stored() {
        let root = tempfile::tempdir().unwrap();
        let blobs = Blobs::new(root.path());
        let sha = Digest::of(b"hello");
        for bad in [&b"hullo"[..], b"hell", b"hello!"] {
            let e = blobs.put("f", &sha, 5, bad).unwrap_err();
            assert!(matches!(e, Error::Changed { .. }), "{e}");
        }
        // Stops reading at the size.
        blobs.put("f", &sha, 5, std::io::repeat(0)).unwrap_err();
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);

        blobs.put("f", &sha, 5, &b"hello"[..]).unwrap();
        assert!(blobs.holds(&sha, 5).unwrap());
        assert_eq!(blobs.read(&sha, 5).unwrap().unwrap(), b"hello");
        assert_eq!(blobs.read(&sha, 4).unwrap(), None);
    }

    #[test]
    fn damage_counts_as_absent_and_can_be_repaired() {
        let root = tempfile::tempdir().unwrap();
        let blobs = Blobs::new(root.path());
        let sha = Digest::of(b"hello");
        fs::write(blobs.path(&sha), "hullo").unwrap();
        assert!(!blobs.holds(&sha, 5).unwrap());
        assert_eq!(blobs.read(&sha, 5).unwrap(), None);
        let to = root.path().join("out");
        assert!(blobs.copy_to("f", &sha, 5, &to).is_err());
        blobs.put("f", &sha, 5, &b"hello"[..]).unwrap();
        assert!(blobs.holds(&sha, 5).unwrap());
    }
}
