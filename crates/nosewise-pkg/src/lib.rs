//! Packages of plain files, for any runtime that loads files from a folder.
//!
//! A package is a list of hashed files ([`model`]). A static registry holds
//! releases ([`registry`]), [`resolve`] chooses versions, and [`install`]
//! writes them into an environment. What depends on the runtime comes in
//! through [`Runtime`] and [`Layout`]. Nothing here runs a package's files.

pub mod blobs;
pub mod install;
pub mod model;
pub mod pack;
pub mod registry;
pub mod resolve;

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

pub use model::{Digest, Index, Lock, Manifest, Name, Release};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{path}: {source}", path = path.display())]
    Io { path: PathBuf, source: io::Error },
    /// A document, path or name breaks a rule of the format.
    #[error("{0}")]
    Invalid(String),
    /// Bytes are not the ones the hash or size promised.
    #[error("{what}: {reason}. Expected the file with SHA-256 {expected}")]
    Changed {
        what: String,
        reason: String,
        expected: Digest,
    },
    #[error("{what}: {reason}")]
    Download { what: String, reason: String },
    /// No set of versions satisfies every requirement.
    #[error("{0}")]
    Conflict(String),
    /// Doing it would break a promise, such as never changing a release.
    #[error("{0}")]
    Refused(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

fn io_error(path: &Path) -> impl FnOnce(io::Error) -> Error + '_ {
    move |source| Error::Io {
        path: path.to_owned(),
        source,
    }
}

/// The program that loads the installed files.
pub trait Runtime {
    fn name(&self) -> &str;
    fn version(&self) -> &semver::Version;
    /// Those of `paths` that are built into the runtime.
    fn built_in(&self, paths: &BTreeSet<String>) -> Result<BTreeSet<String>>;
}

/// The folder of a package inside an environment, as a relative path with `/`.
pub type Layout = fn(&Name) -> String;
