# Using `nosewise`

There are no packages yet, so build it from source. Everything runs on your machine, and only `nosewise model fetch` uses the network.

## Install

You need Rust (rustup reads the version from `rust-toolchain.toml`) and a C++ compiler for DuckDB. The first build takes several minutes, almost all of it DuckDB.

```sh
git clone https://github.com/PSCatLabs/nosewise
cd nosewise
cargo install --locked --path crates/nosewise
cargo install --locked --path crates/nosewise-import     # for Markdown and Agent Skills
nosewise model fetch                                     # 134 MB, checked against pinned hashes
```

## Import and search

How to index your own skills, documents or other things, with examples: [the website](https://pscatlabs.github.io/nosewise/own.html).

Importers turn a source into a [collection file](collection-format.md), and `nosewise import` adds that file to the catalog. This uses the Rust API guidelines from the repository's test data:

```sh
nosewise-import markdown fixtures/rust-api-guidelines/src --id rust-api-guidelines \
  --title "Rust API Guidelines" -o guidelines.jsonl
nosewise import guidelines.jsonl
nosewise search what should I call a method that converts a value
nosewise describe rust-api-guidelines:naming
nosewise get rust-api-guidelines:naming naming.md --lines 1-40
nosewise doctor
```

| Command | What it does |
|---|---|
| `import FILE...` | Adds collections. Each file replaces the collection with the same id, and only changed text is embedded |
| `remove ID`, `list` | Removes one, or lists them all |
| `search QUERY` | `-c ID`, `-k KIND` and `-t TAG` filter, `--runtime node=22.1.0` leaves out what cannot work with it, `-n 10` gives more results. `-r TEXT`, up to three times, adds the same request in other words, which finds much more when the request is in everyday language |
| `describe REF` | How to use a resource, its files and what it relates to. `REF` is the `collection:id` of a search result |
| `get REF PATH` | Prints a file, whole or `--lines 10-40`. In a pipe the bytes are exact, so `> file` copies it |
| `model fetch`, `model path` | Downloads the model, or says where it is |
| `doctor` | Checks the catalog, the model's hashes, and that a search works |
| `serve` | The MCP server on stdin and stdout |

- `--json` on a reading command prints the full answer. For `search`, `describe` and `get` it is the same as the MCP tools return.
- The catalog is in `--dir`, or `NOSEWISE_HOME`, or `nosewise` in your data folder (`~/Library/Application Support`, `$XDG_DATA_HOME` or `~/.local/share`, `%LOCALAPPDATA%`). The model is in `--model-dir`, or `NOSEWISE_MODEL_DIR`, or inside the catalog's folder.
- A collection, kind or tag that does not exist is an error that lists some that do.
- The first result is only the nearest one. Search cannot say that nothing fits.

An error goes to stderr as `error: <code>: <what to do>`.

| Exit code | Meaning | Codes |
|---|---|---|
| 0 | Done | |
| 1 | Something failed | `io`, `download_failed`, `internal` |
| 2 | The request or a file is wrong | `invalid_request`, `invalid_collection`, and wrong arguments |
| 3 | No such thing here | `not_found`, `not_stored` |
| 4 | Something has to be set up, also from `doctor` | `no_catalog`, `no_model`, `bad_model`, `space_mismatch` |
| 5 | Another import is running; try again | `busy` |

## Use it from an agent

`nosewise serve` is an MCP server with three read-only tools:

| Tool | Returns |
|---|---|
| `search` | Refs, best first, with the passages that matched and where to read them |
| `describe` | One resource: usage, version, licence, requirements, files, relations |
| `get_content` | A file, or some lines of it |

Nothing it finds is installed or run. To use a skill it found, copy the files yourself with `nosewise get`.

**Claude Code**

```sh
claude mcp add nosewise -- nosewise serve            # this project; --scope user for all
```

To allow the tools without a question each time, allow `mcp__nosewise__search`, `mcp__nosewise__describe` and `mcp__nosewise__get_content`.

**Codex**

```sh
codex mcp add nosewise -- nosewise serve
```

If the host does not find `nosewise`, or your folders are not the default ones, give the full path of the program and add `--dir` and `--model-dir` after `serve`.

A running server sees new imports at the next request. The collections it named at the start stay as they were until the host starts it again. If the catalog or the model is missing, the tools say so, and work once that is fixed, without a restart.

The server ends when its input is closed. A search that still runs then has 5 seconds to answer, a limit set by the MCP library (`rmcp`).

### What was tried

On macOS (Apple M4), 2026-12-23:

- Claude Code 2.1.357 with a small model (Haiku), only these three tools allowed, and the server given with `--mcp-config` rather than `claude mcp add`. Three questions that did not name the server were answered from `search` and then the right lines or files of `get_content`. Two about a named resource were answered from `describe`. With the model missing, it reported the error and what to run.
- Codex 0.180.0, one question, with `codex exec` and the server given by `-c mcp_servers...` rather than `codex mcp add`. It added other wordings by itself, then looked up the exact name it had found, read the source and answered correctly. We also read in its source how it handles schemas and results, and changed one schema because of it.
- `nosewise model fetch` into an empty folder (13 s here), then `import`, `search` and `doctor`, on macOS.
- Linux and Windows were not tried by hand.

### What it costs in context

Claude Code and Codex show their model only `structuredContent`, never the text beside it (Claude Code tested; Codex by reading its source, with its default settings). Other clients may show only the text. So the full answer is in the first, and a short text with the same refs, titles, paths and lines in the second. A file's text has to be in both, so `get_content` sends it twice over the pipe, though a model sees one copy.

In bytes, with the three collections below; four bytes are about one token:

| | The model sees (structured) | Text copy |
|---|---|---|
| Every session: instructions | 691 | |
| Every session: `search` (name, description, input schema) | 1,572 | |
| When first used: `describe`, `get_content` | 363 and 764 | |
| `search`, 5 results: median, and range over 55 queries of [eval](../eval/README.md) | 7,533, from 5,939 to 9,105 | 1,469, from 1,048 to 1,805 |
| `describe` | 750 to 5,200 | 400 to 1,600 |
| `get_content`, one section | 1,100 to 1,300 | 900 to 1,200 |
| `get_content`, a 15,261 byte file | 15,847 | 15,318 |

`tools/list` is 10,065 bytes on the wire. Most of that is output schemas; we did not check whether a host passes those to its model. `search` asks Claude Code to load it always (`anthropic/alwaysLoad`), so that it does not first have to be found by a tool search; the other two are loaded when needed.

Limits: a search answer stays under 50,000 bytes, or `token_budget` if that is smaller, but always holds one result. `describe` cuts long lists and texts and says so. `get_content` returns 20,000 characters unless asked for more, at most 60,000, and gives the line to go on from. Claude Code writes a result over 50,000 characters to a file.

### Speed

Release build, Apple M4, 1,124 records in three collections (PSCat 0.8.0, the Rust API guidelines, two Agent Skills), while other builds ran on the machine:

| | Median | Slowest |
|---|---|---|
| Start until the server answers `initialize` | 43 ms | 47 ms (8 runs) |
| First search, which loads the model | 104 ms | 268 ms (8 runs) |
| Later searches | 9.6 ms | 11.2 ms (95th percentile of 240) |

Two other wordings make a search about 2.8 times as long: 341 against 939 ms in the median of 39 queries, on the same machine under so much load that only the ratio means anything.

One `nosewise search` from the shell takes about 0.14 s and 330 MB of memory. Importing all three took 63 s and 1.3 GB. Importing one again without changes took 0.25 s.
