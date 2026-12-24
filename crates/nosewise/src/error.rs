//! One error type for the command line and MCP.

use std::fmt;

use nosewise_core::search::QueryError;
use nosewise_embed::ModelError;
use nosewise_store::StoreError;

/// A stable code, and a message that says what to do next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub code: &'static str,
    pub message: String,
}

impl Error {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Error {
            code,
            message: message.into(),
        }
    }

    /// The exit code of the command line, documented in `docs/usage.md`.
    pub fn exit_code(&self) -> u8 {
        match self.code {
            "invalid_request" | "invalid_collection" => 2,
            "not_found" | "not_stored" => 3,
            "no_catalog" | "no_model" | "bad_model" | "space_mismatch" => 4,
            "busy" => 5,
            _ => 1,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for Error {}

impl From<QueryError> for Error {
    fn from(e: QueryError) -> Self {
        let (code, message) = match e {
            QueryError::InvalidRequest(m) => ("invalid_request", m),
            QueryError::NotFound(m) => ("not_found", m),
            QueryError::NotStored(m) => ("not_stored", m),
            QueryError::NoCatalog(m) => ("no_catalog", m),
            QueryError::SpaceMismatch(m) => ("space_mismatch", m),
            QueryError::Internal(m) => ("internal", m),
        };
        Error { code, message }
    }
}

impl From<StoreError> for Error {
    fn from(e: StoreError) -> Self {
        let code = match &e {
            StoreError::Invalid(_) => "invalid_collection",
            StoreError::Busy(_) => "busy",
            StoreError::NoCatalog(_)
            | StoreError::SchemaVersion { .. }
            | StoreError::Damaged { .. } => "no_catalog",
            StoreError::UnknownCollection { .. } => "not_found",
            StoreError::Io { .. } => "io",
            StoreError::Embed(_) | StoreError::Database(_) => "internal",
        };
        Error::new(code, e.to_string())
    }
}

impl From<ModelError> for Error {
    fn from(e: ModelError) -> Self {
        match &e {
            ModelError::Missing(_) => Error::new(
                "no_model",
                format!(
                    "{e}: run `nosewise model fetch`, or name its folder with --model-dir or NOSEWISE_MODEL_DIR"
                ),
            ),
            ModelError::Size { .. } | ModelError::Hash { .. } | ModelError::Invalid(_) => {
                Error::new(
                    "bad_model",
                    format!("{e}; move that folder away and run `nosewise model fetch`"),
                )
            }
            ModelError::Occupied { .. } => Error::new("bad_model", e.to_string()),
            ModelError::Io { .. } => Error::new("io", e.to_string()),
            ModelError::Download { .. } => Error::new("download_failed", e.to_string()),
        }
    }
}
