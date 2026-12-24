//! The pinned model files and their verification.

use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use nosewise_core::collection::sha256_hex;

/// One file of a pinned model revision.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ModelFile {
    pub name: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

#[derive(Debug, thiserror::Error)]
pub enum ModelError {
    #[error("model file {} is missing; fetch the model first", .0.display())]
    Missing(PathBuf),
    #[error("{} has the wrong size: expected {expected} bytes, found {found}", .path.display())]
    Size {
        path: PathBuf,
        expected: u64,
        /// For a download that was too long, where reading stopped.
        found: u64,
    },
    #[error("{} has the wrong SHA-256: expected {expected}, found {found}", .path.display())]
    Hash {
        path: PathBuf,
        expected: &'static str,
        found: String,
    },
    #[error("{}: {source}", .path.display())]
    Io { path: PathBuf, source: io::Error },
    #[error("{} exists but is not this model ({reason}); move it away or choose another folder", .path.display())]
    Occupied {
        path: PathBuf,
        reason: Box<ModelError>,
    },
    #[error("downloading {file} failed: {reason}")]
    Download { file: &'static str, reason: String },
    #[error("cannot use the model: {0}")]
    Invalid(String),
}

pub(crate) fn io_error(path: &Path) -> impl FnOnce(io::Error) -> ModelError {
    let path = path.to_owned();
    move |source| ModelError::Io { path, source }
}

/// Reads a file and checks its size and hash. Callers parse the returned bytes,
/// so what was checked is exactly what is used.
pub(crate) fn read_verified(dir: &Path, file: &ModelFile) -> Result<Vec<u8>, ModelError> {
    let path = dir.join(file.name);
    let input = File::open(&path).map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => ModelError::Missing(path.clone()),
        _ => io_error(&path)(e),
    })?;
    // Checked before reading, so a huge wrong file is not read.
    let found = input.metadata().map_err(io_error(&path))?.len();
    let wrong_size = |found| ModelError::Size {
        path: path.clone(),
        expected: file.size,
        found,
    };
    if found != file.size {
        return Err(wrong_size(found));
    }
    let mut bytes = Vec::with_capacity(file.size as usize + 1);
    input
        .take(file.size + 1)
        .read_to_end(&mut bytes)
        .map_err(io_error(&path))?;
    if bytes.len() as u64 != file.size {
        return Err(wrong_size(bytes.len() as u64));
    }
    let found = sha256_hex(&bytes);
    if found != file.sha256 {
        return Err(ModelError::Hash {
            path,
            expected: file.sha256,
            found,
        });
    }
    Ok(bytes)
}

pub(crate) fn verify(dir: &Path, files: &[ModelFile]) -> Result<(), ModelError> {
    files
        .iter()
        .try_for_each(|file| read_verified(dir, file).map(drop))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::fs;

    use super::*;

    /// A tiny stand-in for the model: `a.txt` = "hello", `b.txt` = "world!".
    pub(crate) const FILES: [ModelFile; 2] = [
        ModelFile {
            name: "a.txt",
            size: 5,
            sha256: "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824",
        },
        ModelFile {
            name: "b.txt",
            size: 6,
            sha256: "711e9609339e92b03ddc0a211827dba421f38f9ed8b9d806e1ffdd8c15ffa03d",
        },
    ];

    pub(crate) fn write_good(dir: &Path) {
        fs::write(dir.join("a.txt"), "hello").unwrap();
        fs::write(dir.join("b.txt"), "world!").unwrap();
    }

    #[test]
    fn good_files_pass() {
        let dir = tempfile::tempdir().unwrap();
        write_good(dir.path());
        verify(dir.path(), &FILES).unwrap();
        assert_eq!(read_verified(dir.path(), &FILES[0]).unwrap(), b"hello");
    }

    #[test]
    fn missing_changed_and_resized_files_are_told_apart() {
        let dir = tempfile::tempdir().unwrap();
        write_good(dir.path());

        fs::write(dir.path().join("b.txt"), "World!").unwrap();
        let e = verify(dir.path(), &FILES).unwrap_err();
        assert!(matches!(e, ModelError::Hash { .. }), "{e}");
        assert!(e.to_string().contains("b.txt"), "{e}");

        fs::write(dir.path().join("b.txt"), "world").unwrap();
        let e = verify(dir.path(), &FILES).unwrap_err();
        assert!(matches!(e, ModelError::Size { found: 5, .. }), "{e}");

        fs::remove_file(dir.path().join("b.txt")).unwrap();
        let e = verify(dir.path(), &FILES).unwrap_err();
        assert!(matches!(e, ModelError::Missing(_)), "{e}");
        assert!(e.to_string().contains("b.txt"), "{e}");
    }
}
