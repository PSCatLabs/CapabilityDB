//! The file: schema, settings and opening.

use std::path::Path;

use duckdb::{AccessMode, Config, Connection};
use nosewise_core::embed::Space;

use crate::StoreError;

pub const FILE: &str = "catalog.duckdb";
pub const SCHEMA_VERSION: i64 = 1;

/// Structured values are JSON text, read by our own code: the JSON extension
/// is not needed. `records.ix` and `vectors.ix` count from 0 without gaps.
/// A vector belongs to a text, so records with equal text share one.
pub fn schema(dimension: usize) -> String {
    format!(
        "CREATE TABLE meta (schema_version BIGINT, document_space_id VARCHAR, space VARCHAR);
         CREATE TABLE collections (id VARCHAR, header VARCHAR);
         CREATE TABLE resources (collection VARCHAR, id VARCHAR, json VARCHAR);
         CREATE TABLE records (ix BIGINT, collection VARCHAR, resource VARCHAR,
                               text_hash VARCHAR, json VARCHAR);
         CREATE TABLE contents (collection VARCHAR, resource VARCHAR, path VARCHAR,
                                json VARCHAR, body VARCHAR);
         CREATE TABLE edges (collection VARCHAR, from_ref VARCHAR, to_ref VARCHAR, json VARCHAR);
         CREATE TABLE vectors (ix BIGINT, text_hash VARCHAR, embedding FLOAT[{dimension}]);"
    )
}

/// DuckDB can fetch extensions while planning a query. Never let it.
fn offline(config: Config) -> duckdb::Result<Config> {
    config
        .enable_autoload_extension(false)?
        .with("autoinstall_known_extensions", "false")?
        .with("allow_community_extensions", "false")
}

/// Opens a new file for writing.
pub fn create(path: &Path) -> duckdb::Result<Connection> {
    Connection::open_with_flags(path, offline(Config::default())?)
}

/// The space of the vectors in a catalog.
pub struct StoredSpace {
    /// `Space::document_id` when it was written. Two catalogs or embedders
    /// with the same one have vectors that can be compared.
    pub document_id: String,
    pub space: Space,
}

pub struct Opened {
    pub conn: Connection,
    pub stored: StoredSpace,
}

/// Opens an existing catalog read-only and checks that we can read it.
/// The connection can reach no other file and no network, and cannot spill.
pub fn open(path: &Path) -> Result<Opened, StoreError> {
    let damaged = |message: String| StoreError::Damaged {
        path: path.to_owned(),
        message,
    };
    let config = offline(Config::default())?
        .access_mode(AccessMode::ReadOnly)?
        .enable_external_access(false)?
        .with("max_temp_directory_size", "0B")?;
    let conn = Connection::open_with_flags(path, config).map_err(|e| damaged(e.to_string()))?;
    let found: i64 = conn
        .query_row("SELECT schema_version FROM meta", [], |r| r.get(0))
        .map_err(|e| damaged(e.to_string()))?;
    if found != SCHEMA_VERSION {
        return Err(StoreError::SchemaVersion {
            path: path.to_owned(),
            found,
        });
    }
    let (document_id, space): (String, String) = conn
        .query_row("SELECT document_space_id, space FROM meta", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .map_err(|e| damaged(e.to_string()))?;
    let space = serde_json::from_str(&space).map_err(|e| damaged(e.to_string()))?;
    let stored = StoredSpace { document_id, space };
    Ok(Opened { conn, stored })
}

#[cfg(test)]
mod tests {
    use super::*;
    use nosewise_core::embed::{Embedder, StubEmbedder};

    fn setting(conn: &Connection, name: &str) -> String {
        conn.query_row(
            &format!("SELECT current_setting('{name}')::VARCHAR"),
            [],
            |r| r.get(0),
        )
        .unwrap()
    }

    /// Fails if a new engine version renames a setting or changes a default.
    #[test]
    fn no_connection_can_fetch_an_extension() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        let conn = create(&path).unwrap();
        conn.execute_batch(&schema(2)).unwrap();
        let space = serde_json::to_string(StubEmbedder::default().space()).unwrap();
        conn.execute(
            "INSERT INTO meta VALUES (?, 'x', ?)",
            duckdb::params![SCHEMA_VERSION, space],
        )
        .unwrap();
        let off = [
            "autoinstall_known_extensions",
            "autoload_known_extensions",
            "allow_community_extensions",
        ];
        for name in off {
            assert_eq!(setting(&conn, name), "false", "{name}");
        }
        conn.close().unwrap();

        let conn = open(&path).unwrap().conn;
        for name in off.into_iter().chain(["enable_external_access"]) {
            assert_eq!(setting(&conn, name), "false", "{name}");
        }
        for sql in [
            "INSTALL fts",
            "LOAD fts",
            "SELECT stem('running', 'english')",
            "SELECT * FROM 'https://example.invalid/x.parquet'",
            "SELECT * FROM read_csv('/etc/hosts')",
            "SET enable_external_access = true",
            "DELETE FROM meta",
        ] {
            assert!(conn.execute_batch(sql).is_err(), "{sql}");
        }
    }
}
