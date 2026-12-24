//! Writing: build a complete new file, then rename it over the old one.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::path::Path;

use duckdb::types::Value;
use duckdb::{Connection, params};
use nosewise_core::collection::{Collection, Edge, Record};
use nosewise_core::embed::{EmbedError, Embedder, Space, normalize};

use crate::db::StoredSpace;
use crate::{ImportReport, StoreError, catalog_path, db};

const LOCK_FILE: &str = "catalog.lock";
const BUILD_PREFIX: &str = ".nosewise-build-";
const EMBED_BATCH: usize = 32;
/// The largest fixed-size array DuckDB accepts.
const MAX_DIMENSION: usize = 100_000;

/// Replaces the collection `c.header.id` whole and keeps the others.
///
/// Vectors are copied from the old catalog when the embedding space and the
/// text are the same; the query prefix does not matter. If `e` uses another
/// space, the texts of every collection are embedded again, because one
/// catalog has one space.
/// `progress` gets texts embedded so far and in total. On an error the old
/// catalog stays as it was.
pub fn import(
    dir: &Path,
    c: &Collection,
    e: &dyn Embedder,
    progress: &mut dyn FnMut(usize, usize),
) -> Result<ImportReport, StoreError> {
    c.validate()?;
    let dimension = e.space().dimension;
    if !(1..=MAX_DIMENSION).contains(&dimension) {
        return Err(EmbedError(format!("unsupported dimension {dimension}")).into());
    }
    fs::create_dir_all(dir).map_err(|err| StoreError::io("create", dir, err))?;
    let writer = Writer::lock(dir)?;
    let old = match catalog_path(dir).try_exists() {
        Ok(true) => Some(db::open(&catalog_path(dir))?.stored),
        Ok(false) => None,
        Err(err) => return Err(StoreError::io("read", dir, err)),
    };
    writer.rebuild(old.as_ref(), &c.header.id, Some((c, e)), progress)
}

/// Removes one collection. On an error the old catalog stays as it was.
pub fn remove(dir: &Path, collection: &str) -> Result<(), StoreError> {
    let path = catalog_path(dir);
    if !path.exists() {
        return Err(StoreError::NoCatalog(dir.to_owned()));
    }
    let writer = Writer::lock(dir)?;
    let old = db::open(&path)?;
    let mut known: Vec<String> = Vec::new();
    let mut statement = old.conn.prepare("SELECT id FROM collections ORDER BY id")?;
    for id in statement.query_map([], |r| r.get(0))? {
        known.push(id?);
    }
    if !known.iter().any(|id| id == collection) {
        return Err(StoreError::UnknownCollection {
            id: collection.to_owned(),
            known: known.join(", "),
        });
    }
    drop(statement);
    let stored = old.stored;
    drop(old.conn);
    writer.rebuild(Some(&stored), collection, None, &mut |_, _| {})?;
    Ok(())
}

/// Holds the writer lock of a folder. The system drops the lock when the
/// process ends, however it ends, so the file is never deleted: its presence
/// means nothing.
struct Writer<'a> {
    dir: &'a Path,
    _lock: File,
}

impl<'a> Writer<'a> {
    fn lock(dir: &'a Path) -> Result<Self, StoreError> {
        let path = dir.join(LOCK_FILE);
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .map_err(|e| StoreError::io("open", &path, e))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(StoreError::Busy(dir.to_owned())),
            Err(TryLockError::Error(e)) => return Err(StoreError::io("lock", &path, e)),
        }
        clean_up(dir);
        Ok(Writer { dir, _lock: lock })
    }

    fn rebuild(
        &self,
        old: Option<&StoredSpace>,
        id: &str,
        put: Option<(&Collection, &dyn Embedder)>,
        progress: &mut dyn FnMut(usize, usize),
    ) -> Result<ImportReport, StoreError> {
        let io_error = |action, path: &Path| {
            let path = path.to_owned();
            move |e: io::Error| StoreError::io(action, &path, e)
        };
        // Removed on drop, so also after an error.
        let build = tempfile::Builder::new()
            .prefix(BUILD_PREFIX)
            .tempdir_in(self.dir)
            .map_err(io_error("create a folder in", self.dir))?;
        let new = build.path().join(db::FILE);
        let conn = db::create(&new)?;
        let report = self.fill(&conn, old, id, put, progress)?;
        conn.execute_batch("CHECKPOINT")?;
        conn.close().map_err(|(_, e)| e)?;
        let wal = build.path().join(format!("{}.wal", db::FILE));
        if wal.exists() {
            let e = io::Error::other("DuckDB left a write-ahead log behind");
            return Err(StoreError::io("finish", &wal, e));
        }
        OpenOptions::new()
            .write(true)
            .open(&new)
            .and_then(|f| f.sync_all())
            .map_err(io_error("sync", &new))?;
        let path = catalog_path(self.dir);
        fs::rename(&new, &path).map_err(io_error("replace", &path))?;
        // The new catalog is in place. Not every file system can sync a
        // folder, and failing now would report a change as not made.
        if let Ok(folder) = File::open(self.dir) {
            let _ = folder.sync_all();
        }
        Ok(report)
    }

    fn fill(
        &self,
        conn: &Connection,
        old: Option<&StoredSpace>,
        id: &str,
        put: Option<(&Collection, &dyn Embedder)>,
        progress: &mut dyn FnMut(usize, usize),
    ) -> Result<ImportReport, StoreError> {
        let mut report = ImportReport {
            collection: id.to_owned(),
            ..Default::default()
        };
        let space = put
            .map(|(_, e)| e.space())
            .or(old.map(|o| &o.space))
            .expect("remove needs a catalog");
        report.space_changed = old.is_some_and(|o| o.document_id != space.document_id());
        conn.execute_batch(&db::schema(space.dimension))?;
        conn.execute(
            "INSERT INTO meta VALUES (?, ?, ?)",
            params![db::SCHEMA_VERSION, space.document_id(), json(space)],
        )?;
        if old.is_some() {
            let path = catalog_path(self.dir);
            let path = path.to_str().ok_or_else(|| {
                let e = io::Error::other("the path is not valid UTF-8");
                StoreError::io("open", &path, e)
            })?;
            conn.execute_batch(&format!(
                "ATTACH '{}' AS old (READ_ONLY)",
                path.replace('\'', "''")
            ))?;
            // Collections are kept in id order, so the result does not depend
            // on the order of imports.
            copy_others(conn, "<", id)?;
        }
        if let Some((c, _)) = put {
            append(conn, c)?;
            report.resources = c.resources.len();
            report.records = c.records.len();
        }
        if old.is_some() {
            copy_others(conn, ">", id)?;
            report.removed = count(
                conn,
                "SELECT count(*) FROM old.resources WHERE collection = ?1 AND id NOT IN
                 (SELECT id FROM resources WHERE collection = ?1)",
                id,
            )?;
            if !report.space_changed {
                conn.execute_batch(
                    "INSERT INTO vectors
                     SELECT row_number() OVER (ORDER BY ix) - 1, text_hash, embedding
                     FROM old.vectors
                     WHERE text_hash IN (SELECT text_hash FROM records) ORDER BY ix",
                )?;
            }
            report.reused = count(
                conn,
                "SELECT count(*) FROM records WHERE collection = ?
                 AND text_hash IN (SELECT text_hash FROM vectors)",
                id,
            )?;
            conn.execute_batch("DETACH old")?;
        }
        if let Some((_, e)) = put {
            report.embedded = embed_missing(conn, e, progress)?;
        }
        Ok(report)
    }
}

/// Deletes what a killed writer left. The caller holds the lock, so no other
/// writer is alive. Only files that a build makes are deleted; a folder that
/// holds anything else stays.
fn clean_up(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let ours = entry
            .file_name()
            .to_str()
            .is_some_and(|n| n.starts_with(BUILD_PREFIX));
        // `file_type` does not follow links.
        if !ours || !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let build = entry.path();
        let _ = fs::remove_file(build.join(db::FILE));
        let _ = fs::remove_file(build.join(format!("{}.wal", db::FILE)));
        let spill = build.join(format!("{}.tmp", db::FILE));
        if spill.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            for file in fs::read_dir(&spill).into_iter().flatten().flatten() {
                if file
                    .file_name()
                    .to_string_lossy()
                    .starts_with("duckdb_temp")
                {
                    let _ = fs::remove_file(file.path());
                }
            }
            let _ = fs::remove_dir(&spill);
        }
        let _ = fs::remove_dir(&build);
    }
}

/// `side` is `<` or `>`.
fn copy_others(conn: &Connection, side: &str, id: &str) -> duckdb::Result<()> {
    for (table, key) in [
        ("collections", "id"),
        ("resources", "collection"),
        ("contents", "collection"),
        ("edges", "collection"),
    ] {
        conn.execute(
            &format!("INSERT INTO {table} SELECT * FROM old.{table} WHERE {key} {side} ?"),
            [id],
        )?;
    }
    let base: i64 = conn.query_row("SELECT count(*) FROM records", [], |r| r.get(0))?;
    conn.execute(
        &format!(
            "INSERT INTO records
             SELECT {base} + row_number() OVER (ORDER BY ix) - 1,
                    collection, resource, text_hash, json
             FROM old.records WHERE collection {side} ? ORDER BY ix"
        ),
        [id],
    )?;
    Ok(())
}

fn append(conn: &Connection, c: &Collection) -> duckdb::Result<()> {
    let id = &c.header.id;
    conn.execute(
        "INSERT INTO collections VALUES (?, ?)",
        params![id, json(&c.header)],
    )?;

    let mut rows = conn.appender("resources")?;
    for r in &c.resources {
        rows.append_row(params![id, r.id, json(r)])?;
    }
    rows.flush()?;

    let base: i64 = conn.query_row("SELECT count(*) FROM records", [], |r| r.get(0))?;
    let mut rows = conn.appender("records")?;
    for (ix, r) in (base..).zip(&c.records) {
        rows.append_row(params![ix, id, r.resource, r.text_hash(), json(r)])?;
    }
    rows.flush()?;

    let mut rows = conn.appender("contents")?;
    for file in &c.contents {
        let mut entry = file.clone();
        let body = entry.text.take();
        rows.append_row(params![id, file.resource, file.path, json(&entry), body])?;
    }
    rows.flush()?;

    // Both ends are stored as `collection:id`, so an edge can be found and
    // read from the other side.
    let mut rows = conn.appender("edges")?;
    for edge in &c.edges {
        let edge = Edge {
            from: format!("{id}:{}", edge.from),
            to: match edge.to.contains(':') {
                true => edge.to.clone(),
                false => format!("{id}:{}", edge.to),
            },
            ..edge.clone()
        };
        rows.append_row(params![id, edge.from, edge.to, json(&edge)])?;
    }
    rows.flush()
}

fn embed_missing(
    conn: &Connection,
    e: &dyn Embedder,
    progress: &mut dyn FnMut(usize, usize),
) -> Result<usize, StoreError> {
    let mut missing: Vec<(String, String)> = Vec::new();
    let mut statement = conn.prepare(
        "SELECT text_hash, any_value(json) FROM records
         WHERE text_hash NOT IN (SELECT text_hash FROM vectors)
         GROUP BY text_hash ORDER BY min(ix)",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let record: String = row.get(1)?;
        let record: Record = serde_json::from_str(&record)
            .map_err(|e| EmbedError(format!("a stored record cannot be read: {e}")))?;
        missing.push((row.get(0)?, record.embedding_text()));
    }
    let total = missing.len();
    progress(0, total);
    let base: i64 = conn.query_row("SELECT count(*) FROM vectors", [], |r| r.get(0))?;
    let mut ix = base;
    let mut done = 0;
    let mut out = conn.appender("vectors")?;
    for batch in missing.chunks(EMBED_BATCH) {
        let texts: Vec<String> = batch.iter().map(|(_, text)| text.clone()).collect();
        let vectors = e.embed_documents(&texts)?;
        if vectors.len() != texts.len() {
            return Err(EmbedError(format!(
                "the model returned {} vectors for {} texts",
                vectors.len(),
                texts.len()
            ))
            .into());
        }
        for ((hash, _), vector) in batch.iter().zip(vectors) {
            out.append_row(params![ix, hash, Value::Array(checked(vector, e.space())?)])?;
            ix += 1;
        }
        done += batch.len();
        progress(done, total);
    }
    out.flush()?;
    Ok(total)
}

/// DuckDB would store a zero or non-finite vector and score it `NaN`.
pub fn checked(vector: Vec<f32>, space: &Space) -> Result<Vec<Value>, EmbedError> {
    if vector.len() != space.dimension {
        return Err(EmbedError(format!(
            "the model returned {} dimensions, not {}",
            vector.len(),
            space.dimension
        )));
    }
    Ok(normalize(vector)?.into_iter().map(Value::Float).collect())
}

fn count(conn: &Connection, sql: &str, id: &str) -> duckdb::Result<usize> {
    conn.query_row(sql, [id], |r| r.get::<_, i64>(0))
        .map(|n| n as usize)
}

fn json(value: &impl serde::Serialize) -> String {
    serde_json::to_string(value).expect("these types always serialize")
}
