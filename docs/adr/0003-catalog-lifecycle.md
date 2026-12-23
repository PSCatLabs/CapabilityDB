# 0003: DuckDB, rebuilt into a new file and swapped in

**Decision.** The catalog is one DuckDB file. Searching opens it read-only. Every change builds a complete new file beside it, checkpoints and closes it, then renames it over the old one. A lock file admits one writer at a time. A running server notices the new file before each request and reopens it.

**Why.** DuckDB lets no other process open a file that one process has open for writing, not even to read ([audit](../audit/technology.md), section 2.6). With a swap, readers never block, never see half an update, and a failed import changes nothing.

**Consequences.**
- Search is an exact cosine scan: 31 ms p50 at 100,000 vectors in the audit. The VSS and FTS extensions are not used, because both download at run time. Automatic extension install and load are turned off.
- Embeddings are copied from the old file when the space and text hash match, so an update embeds only what changed.
- Importing a collection replaces it whole. A resource missing from the new file is gone, so there are no tombstones yet. Incremental distribution (M4) will need them.
- A schema version is stored in the file. An unknown version is refused with a message to rebuild; collection files, not the catalog, are the durable source.
