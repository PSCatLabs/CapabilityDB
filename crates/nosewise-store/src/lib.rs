//! The catalog: one DuckDB file, rebuilt whole and swapped in.
//!
//! [`import`] and [`remove`] build a complete new file beside the old one and
//! rename it into place. [`Searcher`] opens the file read-only and keeps
//! answering from it until [`Searcher::refresh`]. See ADRs 0003 and 0005.

mod build;
mod db;
mod page;
mod searcher;
mod snippet;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use nosewise_core::collection::{FormatError, Source};
use nosewise_core::embed::EmbedError;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub use build::{import, remove};
pub use searcher::{RankOptions, Searcher};

/// Where the catalog of `dir` is.
pub fn catalog_path(dir: &Path) -> PathBuf {
    dir.join(db::FILE)
}

/// What an import did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ImportReport {
    pub collection: String,
    /// Resources in the collection now.
    pub resources: usize,
    /// Records in the collection now.
    pub records: usize,
    /// Texts sent to the model. Equal texts are embedded once.
    pub embedded: usize,
    /// Records of this collection whose vector was already in the catalog.
    pub reused: usize,
    /// Resources that were in the collection before and are gone.
    pub removed: usize,
    /// The embedder differs from the one used before, so every collection in
    /// the catalog was embedded again. `embedded` includes them.
    pub space_changed: bool,
}

/// One collection in the catalog.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CollectionInfo {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Number of resources of each kind.
    pub kinds: BTreeMap<String, usize>,
    /// Number of searchable records.
    pub records: usize,
    /// Where the material was read from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("invalid collection: {0}")]
    Invalid(#[from] FormatError),
    #[error("another import or removal is running on {}; try again when it has finished", .0.display())]
    Busy(PathBuf),
    #[error("no catalog in {}; import a collection first", .0.display())]
    NoCatalog(PathBuf),
    #[error("no collection {id:?} in the catalog; it has: {known}")]
    UnknownCollection { id: String, known: String },
    #[error(
        "{} has schema version {found}, this program reads {}; delete the file and import your collections again",
        path.display(), db::SCHEMA_VERSION
    )]
    SchemaVersion { path: PathBuf, found: i64 },
    #[error("cannot open {} as a catalog: {message}. If the file is damaged, delete it and import your collections again", path.display())]
    Damaged { path: PathBuf, message: String },
    #[error(transparent)]
    Embed(#[from] EmbedError),
    #[error("{action} {}: {source}", path.display())]
    Io {
        action: &'static str,
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("database: {0}")]
    Database(#[from] duckdb::Error),
}

impl StoreError {
    fn io(action: &'static str, path: &Path, source: std::io::Error) -> Self {
        StoreError::Io {
            action,
            path: path.to_owned(),
            source,
        }
    }
}
