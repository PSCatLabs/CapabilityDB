# Technology and prior-art audit

Date: 2026-12-23. Host: Apple M4 (10 cores), 16 GB, macOS 27.2.1, Rust 1.96.1, cmake 4.3.4; no protoc, onnxruntime or duckdb CLI.

How to read this file:

- **[tested]**: observed by running a spike on this host today.
- **[source]**: read in the primary source linked beside it (docs, repository or crate source), not run.
- **[unverified]**: neither; do not build on it without checking.

Timings are single-machine observations, mostly 1 to 5 runs, with a warm OS file cache. They are not benchmarks.

Spikes (`duck`, `mcp`, `feml`, `candl`, `m2v`, `combined`) were throwaway projects and are not kept; the snippets worth keeping are inlined below.

## 1. Recommendations

| Concern | Choice | Main reason |
|---|---|---|
| Store | `duckdb` 1.20001.0, features `bundled`, `json`, `parquet` | Engine v2.0.1, static, builds with the network blocked |
| Vector search | `FLOAT[N]` + `array_cosine_similarity`, exact scan | 31 ms p50 at 100k x 384; no extension needed |
| HNSW/VSS | Do not use now | Download at run time, experimental persistence, index ignored after reopen (section 2.5) |
| Lexical search | Our own BM25/token scoring, not the DuckDB `fts` extension | `fts` is a run-time download; without it searches fail, and with its incremental index writes fail too |
| MCP | `rmcp` 3.17.0 over stdio | Official SDK; structured output and output schemas; the Skills extension is built in |
| Embeddings, default | `candle` 0.11.1 + `bge-small-en-v1.5` (384-d, MIT) | Pure Rust, no binary download, same scores as ONNX; about 6 ms per query with Accelerate |
| Embeddings, light option | `model2vec-rs` 0.6.1 + `potion-base-8M` (256-d, MIT) | 30 MB model, microseconds per query, weaker on indirect queries |
| Versions / resolver | `semver` 1.0.28 + `pubgrub` 0.4.0 | One version per package, readable conflict reports. Accept MPL-2.0 first |
| Archives | `tar` 0.4.47 + `zstd` 0.14.6 with our own entry checks | `tar` alone silently accepts or skips hostile entries |
| Integrity | `sha2` 0.11.3, `ed25519-dalek` 3.0.0 | Permissive, compiled and round-tripped |

## 2. DuckDB

### 2.1 Crate and build

- Crate `duckdb` 1.20001.0 (MIT, 2026-11-20, MSRV 1.88), <https://github.com/duckdb/duckdb-rs>. `SELECT version()` returns **v2.0.1**: the crate number encodes the engine version and is not the engine version. [tested]
- DuckDB 2.0.0 was released on 2026-10-21 as an LTS release ([announcement](https://duckdb.org/2026/10/21/announcing-duckdb-200)). [source]

| Build (clean, release, 10 cores) | Wall | `target/` | Binary | Crates |
|---|---|---|---|---|
| `bundled` | 282 s | 802 MB | 59.0 MB | 115 |
| `bundled,json,parquet` | 351 s | 836 MB | 63.2 MB | 115 |

Light network fetches overlapped both builds, so treat the times as upper-end figures. An incremental rebuild after editing our own code takes seconds.

- **`bundled` alone contains neither Parquet nor JSON.** `COPY ... (FORMAT parquet)`, `read_parquet` and `->>` all fail with a catalog error. Adding the `json` and `parquet` features links them statically; they then work with an empty extension directory. [tested]
- `libduckdb-sys` default features include `download-lib`, so the tree compiles an HTTP/TLS stack (`ureq`, `rustls`, `aws-lc-sys`) as build dependencies even though `bundled` never uses it. `default-features = false` might remove it, but it also drops `capi-v1`. [unverified]
- cmake is not needed for `bundled`; the separate `bundled-cmake` feature uses it. [source: crate features]

### 2.2 Vectors [tested]

- `FLOAT[384]` columns and `array_cosine_similarity` work with no extension.
- All three ways of binding a query vector work with `?::FLOAT[384]`: `Value::List`, `Value::Array`, and a text literal `"[0.1,...]"`. `ToSql` exists for `Vec<u8>` but not `Vec<f32>`, so convert it. The Appender also accepts `Value::Array`.
- Different dimensions fail at bind time: `Array arguments must be of the same size`.
- **A zero vector gives `NaN`, not an error.** Reject empty or zero embeddings before insert.
- Exact top-3 with a bound parameter, synthetic random vectors:

| Rows x dim | p50 | p95 | DB file | Parquet (zstd) |
|---|---|---|---|---|
| 10,000 x 384 | 5.8 ms | 8.4 ms | 13.9 MB | 5.3 MB |
| 100,000 x 384 | 30.9 ms | 33.0 ms | 158 MB | 53 MB |

The synthetic values have only 2,000 distinct levels, so real embeddings will probably compress less well. Row-by-row inserts ran at about 2,700 to 4,000 rows/s in one transaction; use the Appender for bulk loads (its speed was not measured).

```rust
let q = Value::List(vec.iter().map(|f| Value::Float(*f)).collect());
conn.prepare("SELECT id, array_cosine_similarity(emb, ?::FLOAT[384]) s FROM docs ORDER BY s DESC LIMIT ?")?;
```

### 2.3 Parquet [tested]

`COPY docs TO 'x.parquet' (FORMAT parquet, COMPRESSION zstd)` works. **The fixed-size array comes back as `FLOAT[]` (a list)**; cast with `emb::FLOAT[384]` on import. All 10,000 vectors compared equal after a round trip.

### 2.4 FTS extension [tested]

- **Not bundled, and there is no Cargo feature for it.** `INSTALL fts` downloads an 11.3 MB binary (0.4 s here) into the extension directory. Without that, `LOAD fts` fails.
- It works once installed: stemming, BM25, and in 2.0 an `incremental = 1` option that maintains the index with triggers.
- **When the extension is missing in a later session, `match_bm25` fails. With `incremental = 1`, a plain `INSERT` into the table fails as well**, because the triggers call `stem`; with the default index, inserts still work but the index goes stale. That makes it a poor fit for an offline-first catalog.
- Recommendation: do lexical scoring in our own code (or in SQL over a term table). If FTS is ever used, treat it as an optional derived index in a separate database.

### 2.5 VSS / HNSW extension [tested]

- Also a run-time download (40.4 MB). Build tested: `3685131eac` on engine v2.0.1.
- On a file database, `CREATE INDEX ... USING hnsw` is refused unless `hnsw_enable_experimental_persistence = true`. The [docs](https://duckdb.org/docs/2.0/core_extensions/vss.html) say WAL recovery is not properly implemented for it, warn of data loss or index corruption after a crash, and advise against production use. The index must fit in RAM and does not count towards `memory_limit`. [source]
- **After reopening a persisted database, the planner used a sequential scan instead of the index**, even after `LOAD vss` and an earlier query on the same table. In the 5,000-row case, it used the index again after an insert into the table. Results stay correct, but the speed-up disappears silently.
- Without the extension, the table can be read but not written (`unknown index type 'hnsw'`).
- Not tested: crash recovery, and HNSW recall or speed against the exact scan.

### 2.6 Two processes on one file [tested with separate OS processes]

| First process | Second read-write | Second read-only |
|---|---|---|
| read-write | fails | **fails** |
| read-only | fails | works |

The error is `IO Error: Could not set lock on file "...": Conflicting lock is held in <path> (PID n)`.

Consequences for the design:

- An MCP server that holds a read-write connection blocks every CLI command, including searches, and a second MCP server.
- An MCP server that holds a read-only connection blocks `index`.
- Suggested pattern: serve from an immutable snapshot file opened read-only; have the indexer build a new file and swap it in with an atomic rename; have servers reopen when it changes. Tested on macOS: with a process holding the old file read-only, a new file was built and renamed over it, and new processes opened it both read-only and read-write. The old reader stayed alive but was not queried again after the swap. Checkpoint and close the new file before renaming, so that no `.wal` file is left behind.
- DuckDB 2.0's Quack protocol supports multi-process writes through a server ([docs](https://duckdb.org/docs/2.0/connect/concurrency.html)). [source] It is unnecessary for local use.

### 2.7 Other 2.0 changes that matter

- New files use storage version 69, which DuckDB before 2.0 cannot open. A 1.5 CLI cannot inspect our catalog. [source: [migration guide](https://duckdb.org/docs/2.0/operations_manual/migration.html)]
- **Any failed statement, even a missing table, aborts the open transaction** (`please ROLLBACK`). Do not probe for tables inside a migration transaction. [tested]
- Set `extension_directory` explicitly and disable auto-install and auto-load, so that a query never triggers a download. The spikes ran this way.

## 3. MCP: `rmcp`

- `rmcp` 3.17.0 (2026-12-22, MSRV 1.88), the official SDK: <https://github.com/modelcontextprotocol/rust-sdk>. crates.io says Apache-2.0; the LICENSE file says older contributions not yet relicensed remain MIT.
- It moves fast (3.17.0 is one day old). Commit `Cargo.lock`.
- Spike: 89 crates, 23 s clean release build, 4.3 MB binary, 279 MB `target/`. [tested]
- Features used: `server`, `macros`, `transport-io` (stdio), `schemars`, `skills-fs`. HTTP would need `transport-streamable-http-server`. [source]

Driven with raw JSON-RPC over stdin [tested]:

- `Result<Json<T>, String>` from a `#[tool]` method produces `outputSchema` in `tools/list`, and both `structuredContent` and a text copy of the JSON in `tools/call`. Results therefore cross the wire twice; which copy the model sees depends on the client.
- An `Err(String)`, or a missing argument, gives a result with `isError: true`. An unknown tool gives JSON-RPC error `-32602`.
- Responses can arrive out of order. Test clients must match on `id`.
- `serverInfo` defaults to `{"name":"rmcp","version":"3.17.0"}`. Set our own name and version.
- Log to stderr only; stdout is the protocol channel.

Protocol versions [tested]:

- The latest is **2026-07-28**, which drops the `initialize` handshake: each request carries its version in `_meta`, and clients call `server/discover`. rmcp serves both styles from the same binary.
- With `initialize`, a request for 2024-11-05, 2025-06-18 or 2025-11-25 is echoed back; a request for 2026-07-28 or an unknown version is answered with 2025-11-25.

### 3.1 Skills over MCP: this changes the design

The official [Skills extension](https://modelcontextprotocol.io/extensions/skills/overview) (`io.modelcontextprotocol/skills`, SEP-2640, status Final, repository [ext-skills](https://github.com/modelcontextprotocol/ext-skills), Apache-2.0) lets a server deliver whole skill packages: `skills/list`, `skills/get`, and files through `resources/read`, with a SHA-256 and size for every file. [source]

- `rmcp` implements it. With `skills-fs`, `SkillCatalog::from_dir` serves a directory tree; `skills/list` returned correct manifests in the spike. [tested]
- **Servers may return an empty or partial list but must answer `skills/get` for every skill they serve, and hosts must support loading by URI.** That suits a large registry: search returns a `skill://` URI, and nothing is enumerated. [source]
- Claude Code supports MCP skills from v2.1.331, shows at most 100 per server, and does not support them in `claude -p`, GitHub Actions or the Agent SDK ([docs](https://code.claude.com/docs/en/mcp)). [source] Whether Claude Code can load an **unlisted** skill by URI is [unverified]; test it before relying on it.
- Codex: a code search of `openai/codex` for the extension identifier found nothing. Support is [unverified], probably absent.
- So keep a plain `get_resource_content` tool as the fallback for every client.

## 4. Local embeddings

### 4.1 Build and run comparison [tested]

| | fastembed 8.1.0 | candle 0.11.1 | model2vec-rs 0.6.1 |
|---|---|---|---|
| Licence | Apache-2.0 | MIT OR Apache-2.0 | MIT (crates.io shows "non-standard" because it uses `license-file`) |
| Crates (normal + build) | 277 | 177 | 141 |
| Clean release build | 62 s | 54 s | 24 s |
| `target/` / binary | 850 MB / 32.0 MB | 525 MB / 3.7 MB | 338 MB / 7.7 MB |
| Downloads a binary at build | **Yes** | No | No |
| Loads from a local directory | Yes, from bytes | Yes, mmap | Yes, by path |

- **fastembed** uses `ort` 2.0.0-rc.15 (still a release candidate). By default its build script downloads a prebuilt static ONNX Runtime 1.31.0 from `cdn.pyke.io`, checks its hash, and caches 80 MB in `~/Library/Caches/ort.pyke.io`, outside the project and `target/`. The copy created by this audit has been deleted. Feature `ort-load-dynamic` avoids the download but needs a runtime library on the user's machine.
- fastembed's built-in `BGESmallENV15` pulls `Xenova/bge-small-en-v1.5`, not the BAAI repository, at revision `ea104dacec62c0de699686887e3f920caeb4f3e3` today; the `Q` variant pulls `Qdrant/bge-small-en-v1.5-onnx-Q` (`aa8f8b060edb00e03bfdd08813a2949946c8ba55`). I found no revision setting in its text-embedding source, so its Hub download probably follows `main` [unverified]. The tests here did not use that path: they loaded BAAI's own `onnx/model.onnx` as a user-defined model.

| Model, runtime | Load | First 20 texts | Warm 20 texts | Warm 1 query | Peak RSS |
|---|---|---|---|---|---|
| bge-small, fastembed | 0.65-1.0 s | 165-212 ms | 105-148 ms | 18-27 ms | 1,144 MB |
| bge-small, candle | 0.05-0.34 s | 136-190 ms | 130-196 ms | 13-16 ms | 279 MB |
| bge-small, candle + `accelerate` | 0.05-0.27 s | 49-56 ms | 46-51 ms | 6 ms | not measured |
| MiniLM-L6, fastembed | 0.59 s | 107 ms | 62 ms | 10 ms | 937 MB |
| MiniLM-L6, candle | 0.04-0.23 s | 89-202 ms | 91-191 ms | 8-10 ms | not measured |
| potion-base-8M | 41 ms | 0.27 ms | 0.03 ms | 2 us | 77 MB |
| potion-retrieval-32M | 103 ms | 0.22 ms | 0.04 ms | 1 us | 289 MB |

"Load" is in a fresh process but mostly with files in the OS cache; the high end is usually the first run. All embedding runs used local directories with `HF_HUB_OFFLINE=1` and an empty `HF_HOME`, or no Hub client at all.

### 4.2 Model files

Downloaded by exact revision and loaded from local directories.

| Model | Revision | Licence | Dim | Pooling | `model.safetensors` |
|---|---|---|---|---|---|
| BAAI/bge-small-en-v1.5 | `5c38ec7c405ec4b44b94cc5a9bb96e735b38267a` | MIT | 384 | CLS | 133.5 MB |
| sentence-transformers/all-MiniLM-L6-v2 | `1110a243fdf4706b3f48f1d95db1a4f5529b4d41` | Apache-2.0 | 384 | mean | 90.9 MB |
| minishlab/potion-base-8M | `bf8b056651a2c21b8d2565580b8569da283cab23` | MIT | 256 | static | 30.2 MB |
| minishlab/potion-retrieval-32M | `6fc8051fab2a1e0ee76689cf08c853792ac285e7` | MIT | 512 | static | 129.2 MB |

SHA-256 of `model.safetensors` (the bge value matches the one Hugging Face publishes; the others are local hashes only):

```
3c9f31665447c8911517620762200d2245a2518d6e7208acc78cd9db317e21ad  bge-small-en-v1.5
53aa51172d142c89d9012cce15ae4d6cc0ca6895895114379cacb4fab128d9db  all-MiniLM-L6-v2
f65d0f325faadc1e121c319e2faa41170d3fa07d8c89abd48ca5358d9a223de2  potion-base-8M
07609e5bd33aad37900b3fd62f4ec96f6daec88ca4d46b9d8b928bfababf6ea0  potion-retrieval-32M
```

SHA-256 of bge `tokenizer.json`: `d241a60d5e8f04cc1b2b3e9ef7a4921b27bf526d9f6050ab90f9267a1f9e5c66`.

### 4.3 Quality sanity check (5 queries, 20 descriptions; not a benchmark) [tested]

Rank of the expected item, with the margin over the best other item. Distractors included "wet sanding", "soft drop shadow", "detect edges", "graph edges" and a near neighbour, dry-brush watercolor with hard edges.

| Query | bge | bge + prefix | MiniLM | potion-8M | potion-32M |
|---|---|---|---|---|---|
| soft wet-on-wet watercolor edges | 2 (-0.029) | 1 (+0.012) | 2 (-0.049) | 1 (+0.127) | 1 (+0.220) |
| metallic balloon lettering effect | 1 | 1 | 1 | 1 | 1 |
| old CRT screen afterglow | 1 (+0.081) | 1 (+0.042) | 1 (+0.006) | 1 (+0.013) | 2 |
| make a graph for my journal article | 1 | 1 | 1 | 2 | 3 |
| paint that blooms and bleeds into damp paper | 1 | 1 | 1 | 1 | 1 |
| Expected item first | 4/5 | **5/5** | 4/5 | 4/5 | 3/5 |

- Where a model missed the watercolor query, the winner was the dry-brush watercolor entry, never an unrelated distractor. The static models do better when words overlap and worse when they do not.
- "Prefix" is bge's query instruction, `Represent this sentence for searching relevant passages: `, on queries only. The model card calls it optional for v1.5. Its first-query margin here is tiny. Decide with the real evaluation corpus.
- bge scores are compressed: unrelated items score 0.6 to 0.7. Do not use an absolute cut-off or show scores as confidence.
- candle and ONNX agreed to three decimals on every bge score shown. The recommended combination (candle with `tokenizers` 0.23.2 and Accelerate) reproduced both bge columns exactly.

### 4.4 Pitfalls found

- **MiniLM's `tokenizer.json` pads every text to 128 tokens.** Building the attention mask from the token count gives plausible but wrong rankings (the CRT query fell to rank 17). Use the tokenizer's attention mask, or override padding.
- candle returns unnormalised vectors; normalise explicitly, and truncate input to 512 tokens.
- `tokenizers` 1.0.0 (2026-12-15) has a new, incompatible API. `candle-core` 0.11.1 uses 0.23.2 and `model2vec-rs` 0.6.1 uses 0.21.4. **Use `tokenizers` 0.23 for now** so that candle and our code share one copy. Adding `model2vec-rs` always brings a second copy (0.21.4) and a second `safetensors`. The candle timings in 4.1 were taken with `tokenizers` 1.0.0.
- candle's `accelerate` feature is for macOS, so it is gated by target in section 8. Linux was not built.
- Part of the embedding's identity, to record per vector: model ID, revision, dimension, pooling, normalised or not, prefix, maximum length.

## 5. Packaging crates

| Crate | Version | Licence | Notes |
|---|---|---|---|
| `semver` | 1.0.28 | MIT OR Apache-2.0 | `1.10.0 > 1.9.0` holds; `^1.2` excludes `1.3.0-rc.1` [tested] |
| `pubgrub` | 0.4.0 | **MPL-2.0** | Also pulls `version-ranges` (MPL-2.0) and `priority-queue` (LGPL-3.0-or-later OR MPL-2.0) |
| `tar` | 0.4.47 | MIT OR Apache-2.0 | Turn off default features to drop xattr support |
| `zstd` | 0.14.6 | BSD-3-Clause | Builds C code; `ruzstd` 0.9.1 (MIT) is a pure-Rust alternative (not tried) |
| `flate2` | 1.1.11 | MIT OR Apache-2.0 | Only needed if `.tar.gz` is accepted; compiled, not exercised |
| `sha2` | 0.11.3 | MIT OR Apache-2.0 | rmcp uses the same 0.11 line |
| `ed25519-dalek` | 3.0.0 | BSD-3-Clause | Sign and verify pass; a wrong message is rejected [tested] |
| `minisign-verify` | 0.3.2 | MIT | Alternative with a standard key and signature file format (not tried) |
| `tempfile` | 3.27.0 | MIT OR Apache-2.0 | Extract to a temporary directory, then rename |

**PubGrub is worthwhile.** PostScript packages share an interpreter's dictionaries, so one version per package is the natural rule, and that is PubGrub's model. The spike resolved a case where the newest version of one dependency had to be rejected, and explained a conflict in plain sentences. `semver::Version` works directly with `Ranges`. We still have to translate `VersionReq` into `Ranges`, define a pre-release rule, and make version choice deterministic. A hand-written backtracking resolver is feasible for small graphs if MPL-2.0 is unwanted; the MPL applies per file, so using the crate unmodified does not affect our own licence choice (not legal advice).

**Safe extraction** [tested against hostile archives]:

| Archive | `tar::Archive::unpack` | Our checks |
|---|---|---|
| `../evil` | returns Ok, skips it silently | rejected |
| `/tmp/evil` | returns Ok, writes `tmp/evil` inside the target | rejected |
| symlink to `/etc`, then write through it | error, but the symlink is left behind | rejected |
| hard link to `/etc/passwd` | error | rejected |
| oversized file | extracted | rejected |

Nothing escaped the target with either method, but the library reports success for archives that should fail. The checks: verify the SHA-256 first; allow only regular files and directories; allow only normal path components; cap file, total and decompressed sizes; do not preserve permissions; use `unpack_in` on a fresh temporary directory. Still to add: entry-count and path-length limits, duplicate and case-colliding names (macOS is case-insensitive).

## 6. Host behaviour: Claude Code and Codex

### 6.1 Agent Skills specification

<https://agentskills.io/specification>, repository `agentskills/agentskills` (Apache-2.0, commit `83021e2be4`, 2026-11-04). [source]

| Field | Required | Limit |
|---|---|---|
| `name` | yes | 1-64 characters; lowercase letters, digits, single hyphens; must match the directory name |
| `description` | yes | 1-1024 characters |
| `license` | no | short text |
| `compatibility` | no | 1-500 characters |
| `metadata` | no | string-to-string map |
| `allowed-tools` | no | space-separated string; experimental |

Guidance: about 100 tokens of metadata, under 5,000 tokens and 500 lines for `SKILL.md`, references one level deep. **There is no `version` or `dependencies` field**; the spec's example keeps a version under `metadata`. Our package data belongs in our own manifest. `skills-ref validate` is the reference validator (not run).

### 6.2 Discovery locations and listing cost [source]

| | Claude Code ([docs](https://code.claude.com/docs/en/skills)) | Codex ([docs](https://learn.chatgpt.com/docs/build-skills)) |
|---|---|---|
| Project | `.claude/skills/<name>/SKILL.md`, from the start directory up to the repository root; nested ones load on demand | `.agents/skills` in every directory from the current one up to the repository root |
| User | `~/.claude/skills/` | `~/.agents/skills/` |
| Admin | managed settings directory | `/etc/codex/skills` |
| Other | plugins, `--add-dir`, claude.ai account, MCP servers | bundled system skills |
| Changes | picked up during the session | detected automatically; restart if not |
| Listing budget | 1% of context; least-used descriptions dropped first; 1,536 characters per entry | 2% of context, or 8,000 characters if unknown |

- **Since 0.176.0 Codex lists only skill names and locations, not descriptions, by default.** Descriptive skill names matter there. (Latest release checked: 0.180.0, 2026-12-23.)
- To activate a found skill natively, copy the whole package into one of these directories. An MCP tool result does not register a skill in either host.

### 6.3 MCP tool search [source]

- **Claude Code** ([docs](https://code.claude.com/docs/en/mcp)): on by default. Only tool names and server instructions load at start. Server instructions, and descriptions of tools loaded upfront, are cut at 4,096 characters; descriptions loaded through search at 16,384. Matching reads only the part within the shorter limit. `_meta["anthropic/alwaysLoad"]: true` on a tool exempts it. `ENABLE_TOOL_SEARCH` accepts `true`, `auto`, `auto:N` and `false`.
- Output limits: 25,000 tokens by default (`MAX_MCP_OUTPUT_TOKENS`), and results over 50,000 characters are written to a file. A tool can raise the latter with `_meta["anthropic/maxResultSizeChars"]`, up to 500,000.
- **Codex**: at tag `rust-v0.180.0`, `tool_search.rs` ranks deferred tools with BM25, and `mcp_tool_exposure.rs` defers all MCP tools when search is enabled. The matching is lexical, so our tool descriptions need the literal words users type.
- Consequence: hosts already handle searching *connected* tools. Our value is searching things that are **not** connected or installed. Consider `alwaysLoad` for the one search tool only.

## 7. Prior art

Activity is the last default-branch commit seen on 2026-12-23. Behaviour is from READMEs unless noted; none of these projects was run.

### 7.1 The three leads

| Lead | What was found | Licence, activity | Reuse? |
|---|---|---|---|
| Skill Depot | Exists: [Ruhal-Doshi/skill-depot](https://github.com/Ruhal-Doshi/skill-depot), TypeScript, 6 stars. MCP server with 9 tools; SQLite + sqlite-vec, local 384-d model; three detail levels | MIT, `f33790d02f`, 2026-04-17 | No. Closest match to our discovery idea. Borrow the detail levels. It mixes read and write tools, which INIT.md section 6 rules out |
| SkillFinder | Exists: [yya007/SkillFinder](https://github.com/yya007/SkillFinder), Python, 7 stars. Not an MCP server: a skill and CLI over a prebuilt index of a claimed 42,000+ skills; FAISS, needs Ollama. [yfge/skill-finder](https://github.com/yfge/skill-finder) is a different project | MIT, `e4ae3366b6`, 2026-06-23 | No. Its index is a possible future import source; check the listed skills' licences |
| Smart MCP | Ambiguous. Closest: [spakcity/smart-mcp](https://github.com/spakcity/smart-mcp) (PyPI `smartmcp-router`), Python, 14 stars. Proxy with two tools, `search_tools` and `call_discovered_tool`; FAISS | MIT, `d17c761c97`, 2026-12-19 | No. Good evidence for a small fixed tool list |

### 7.2 Others

| Project | What it does | Licence, activity | Reuse? |
|---|---|---|---|
| [mcpproxy-go](https://github.com/smart-mcp-proxy/mcpproxy-go) | Gateway in Go; BM25 tool search; quarantines new servers until reviewed | MIT, `6b5d24efad`, 2026-12-23 | No, but its quarantine model is a good trust reference |
| [mcplex](https://github.com/ModernOps888/mcplex) | Rust gateway; keyword and n-gram routing, not embeddings | MIT, `c9015a2142`, 2026-12-22 | No |
| [mcphub](https://github.com/samanhappy/mcphub) | Self-hosted gateway | Apache-2.0, `32a5304533`, 2026-12-23 | No, needs a hosted service |
| [claude-skills-mcp](https://github.com/K-Dense-AI/claude-skills-mcp) | Vector search over skills | Apache-2.0, "no longer hosted or maintained" | No. **It stopped because hosts gained native skills**, so plain skill search is a weak product on its own |
| [semantic-router](https://github.com/aurelio-labs/semantic-router) | Python library for routing by embedding (from its repository description only) | MIT, pushed 2026-12-23 | No, wrong language and problem |

Nothing found combines typed resources, relationships, a package resolver and offline snapshots. That is an absence in a short search, not proof.

### 7.3 MCP registry `server.json`

[Schema and docs](https://github.com/modelcontextprotocol/registry/tree/main/docs/reference/server-json) (`4fff315d9c`, 2026-12-19; MIT moving to Apache-2.0). The limits here are from the draft schema; the live registry's entry used schema version 2025-12-11. Required: `name` (`namespace/name`, 3-200 characters), `description` (**at most 100 characters**) and `version`. Optional: `title`, `repository`, `packages[]` (with `fileSha256`), `remotes[]`, `icons[]`, `_meta`. The live API answers at `https://registry.modelcontextprotocol.io/v0.1/servers`. [tested: one request] The README still calls the registry a preview.

Use: write an import adapter for MCP servers. It describes servers, not individual tools, and 100 characters is thin for semantic search, so tool descriptions have to come from the servers.

### 7.4 Lessons for a static package registry [source]

- **Cargo sparse index** ([reference](https://doc.rust-lang.org/cargo/reference/registry-index.html)): the best template. Plain files over HTTP, a root `config.json`, one file per package with one JSON line per version, a SHA-256 for each, prefix directories, lowercase names. A release is immutable except for its `yanked` flag. An index-entry version field allows the format to change.
- **Maven Central** ([requirements](https://central.sonatype.org/publish/requirements/), [changes](https://central.sonatype.org/faq/can-i-change-a-component/)): published artifacts cannot be changed; signatures, checksums, sources and docs are mandatory. Copy the immutability and required metadata, not the XML or "nearest wins" resolution ([unverified] here).
- **OCI** ([distribution spec](https://github.com/opencontainers/distribution-spec), [image manifest](https://github.com/opencontainers/image-spec/blob/main/manifest.md); Apache-2.0): content addressing by digest, `artifactType` for non-container content, and `subject`/referrers for attaching signatures. It needs a registry API rather than plain static files. Use the `sha256:<hex>` digest form now so an OCI mirror stays possible.

### 7.5 pgvector

<https://github.com/pgvector/pgvector>, v1.0.0, PostgreSQL-style licence, `097668d9b1` (2026-12-23). Exact search by default; indexed `vector` columns go up to 2,000 dimensions, `halfvec` up to 4,000. [source] A sound later option for a hosted multi-writer service. Not needed for M1, and exact search first is the same approach as ours.

## 8. Dependencies that compiled together

One project with exactly these lines was built and run: embedding, DuckDB storage and cosine query, hostile archives, hashing, signing, and dependency resolution. `rmcp` was only linked there; its server ran in its own spike.

Clean release build, run with **all network access denied** by `sandbox-exec` after `cargo fetch`: 296 s, 279 crates, 1.3 GB `target/`, 69.7 MB binary. No build script needs to download anything.

```toml
[package]
edition = "2024"
rust-version = "1.92"   # highest declared MSRV here (pubgrub); only 1.96.1 was tested

[dependencies]
duckdb = { version = "1.20001.0", features = ["bundled", "json", "parquet"] }
rmcp = { version = "3.17.0", features = ["server", "macros", "transport-io", "schemars", "skills-fs"] }
tokio = { version = "1.55", features = ["macros", "rt-multi-thread", "io-std"] }
schemars = "1.2"
serde = { version = "1", features = ["derive"] }
serde_json = "1"
candle-core = "0.11.1"
candle-nn = "0.11.1"
candle-transformers = "0.11.1"
tokenizers = { version = "0.23.2", default-features = false, features = ["fancy-regex"] }
semver = { version = "1.0.28", features = ["serde"] }
pubgrub = "0.4.0"
tar = { version = "0.4.47", default-features = false }
zstd = "0.14.6"
flate2 = "1.1.11"
sha2 = "0.11.3"
ed25519-dalek = "3.0.0"
tempfile = "3.27"

[target.'cfg(target_os = "macos")'.dependencies]
candle-core = { version = "0.11.1", features = ["accelerate"] }
candle-nn = { version = "0.11.1", features = ["accelerate"] }
candle-transformers = { version = "0.11.1", features = ["accelerate"] }
```

Optional light embedder: `model2vec-rs = "0.6.1"`. It was then added to this project and ran correctly beside candle (320 crates, 74.7 MB binary). Put it behind a Cargo feature. With `default-features = false, features = ["local-only", "fancy-regex"]` it was only resolved, not compiled.

Licences: apart from the MPL-2.0 crates in section 5, the tree is permissive; the remaining LGPL mention (`r-efi`) is an alternative in an OR expression. Run `cargo deny` in CI for a proper check.

To keep development builds fast, put DuckDB behind one crate in a workspace so its C++ build is cached.

## 9. Open questions

1. Can Claude Code load an unlisted `skill://` URI from our server? This decides how much of the Skills extension we can use.
2. Which embedding model wins on the real corpus? Five queries cannot settle it. Include int8 bge and the prefix question.
3. How should a running server notice a swapped snapshot and reopen it, and does an old reader keep answering correctly until then?
4. Linux: nothing here was built or run on it.
5. Is MPL-2.0 (`pubgrub`) acceptable to the project owner?
