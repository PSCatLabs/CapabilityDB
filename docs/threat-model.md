# Threat model

What can go wrong between an agent's question and code running on a user's machine, and what stops it. Written 2026-12-23, and kept up to date as parts land.

Every check has one state:

- **in place**: code on `main` does it, and it is named here.
- **planned (#N)**: the text of issue N asks for it.
- **not covered**: nobody has it as a task, even if a decision record states the intention.

## What we protect

1. The user's machine: files, processes, credentials.
2. The agent's behaviour: text it finds must not take over its instructions.
3. The user's queries and private collections.
4. The truth of results: the resource named is the one its publisher released.
5. The search tool staying up and responsive.

## Who controls each input

| Input | Controlled by | Trust |
|---|---|---|
| Command line, model folder, catalog folder | the user | trusted |
| MCP requests | the agent, which untrusted text may already have influenced | read-only access at most |
| Source trees given to an importer | their authors | untrusted |
| Collection files | whoever made them; importers are only one source | untrusted |
| Model files | the model's publisher and host | untrusted until the pinned hash matches |
| Rust crates, CI actions | their maintainers | trusted once pinned |
| Packages, registry index (M2) | publishers and the registry host | untrusted |

Someone who can already write to the user's own files is out of scope.

## Steps

Each step needs its own decision. Finding something never downloads it, downloading never installs it, installing never activates it, and activating never runs it.

| Step | What happens | Who decides |
|---|---|---|
| Discovery | Import a collection, search it, read text from it | the user imports; the agent searches |
| Download | Fetch the model, and later packages | the user, by an explicit command |
| Install | Write a package's files into an environment | the user |
| Activation | Put a skill where a host loads it, or load a library in a program | the user or the host's permission rules, not this tool |
| Execution | Run PostScript, or a skill's scripts | the host and the interpreter; this tool runs neither |

## 1. Discovery

**Hostile collection files.** The reader is `Collection::read` and `Collection::validate` in [`collection.rs`](../crates/nosewise-core/src/collection.rs).

| Threat | Check | State |
|---|---|---|
| One endless line | `read` stops at 16 MiB for a content line. Any other line over 1 MiB is refused | in place |
| Very many lines, or a file whose parsed form is much larger than its bytes | Limits on file size, line count and `ext`. Measured on an Apple M4: a hostile line peaked at 20 to 39 MB, and a file full of the largest `ext` was refused at 551 MB. A valid collection is held in memory whole | in place |
| Malformed or deeply nested JSON, unknown or repeated fields | `serde_json`'s depth limit and `deny_unknown_fields` | in place |
| Duplicate ids, records of missing resources | `validate` | in place |
| An id used as a file path | `valid_id` refuses `..`, empty and absolute parts. Ids still must not become paths | in place |
| Path traversal in content paths | `valid_path` refuses `..`, absolute paths, `\` and `:` | in place |
| Paths that differ only in case, or `a` beside `a/b`, when files are written out | `validate` refuses both | in place |
| Stored text that does not match its hash | `validate` compares size and SHA-256. The file states its own hash, so this finds damage, not forgery | in place |
| A file given only as a `url` | The hash must be 64 hex digits and the URL http or https. We never fetch it, and nothing checks the file an agent downloads | in place |
| Control characters in titles, summaries and usage lines, which can drive a terminal | `validate` refuses them. A file's own text keeps them, so `nosewise` replaces them, and characters that reorder a line, when it prints to a terminal or as plain text. A file or pipe gets a file's exact bytes. The importers and `nosewise-pkg-pscat` clean what they quote. Tests: `a_terminal_gets_no_control_characters`, `warnings_cannot_reorder_a_line`, `untrusted_text_cannot_drive_a_terminal` | in place |

**Importers.**

| Threat | Check | State |
|---|---|---|
| Symlinks out of the source folder, oversized files, too many files, bad frontmatter | Reported, not followed or fatal. Tests in `crates/nosewise-import` | in place |
| The same in the PSCat importer | It reads files through the same code | in place |
| Importing runs code from the source | ADR 0001 forbids it. `importers_start_no_process_and_open_no_connection` in [`programs.rs`](../crates/nosewise-jail/tests/programs.rs) runs each importer where the system kills it if it tries | in place |
| Secrets in an imported folder (`.env`, keys) become searchable | Files with the usual names, and private keys in PEM form, are skipped with a warning. Passwords and tokens inside other files are not found. Test: `likely_secrets_are_left_out` | in place |

**Prompt injection and misleading results.**

| Threat | Check | State |
|---|---|---|
| Retrieved text tells the agent to do something | The server's instructions, the type docs and [ADR 0004](adr/0004-mcp-surface.md) call it data. A model may still obey it; nothing here prevents that | not covered |
| A collection's title or kinds, which the server puts in every session's instructions, carry an instruction | One line each, cleaned, at most 60 and 30 bytes, for at most 10 collections, and marked as their authors' names. A short instruction still fits | in place |
| Injected text uses this server to change something | Exactly three tools, all read-only; a test pins the list | in place |
| A huge result fills the agent's context | Size limits on every response, tested with a hostile collection. `get_content` gives up to 60,000 characters if asked | in place |
| A collection claims a well-known name, which [ADR 0005](adr/0005-ranking.md) puts first | None yet. `names` and titles are not tied to an owner | planned (#21) |
| Look-alike ids, such as a Cyrillic letter in `paintkit` | Ids are ASCII only. Titles are not, and `paintklt` still looks like `paintkit` | in place |
| A top hit taken as proof of a match | A response cannot say that nothing fits | not covered |

**Catalog and queries.**

| Threat | Check | State |
|---|---|---|
| A failed or interrupted import damages the catalog | A complete new file is built, then renamed over the old one. Tests stop an import with an error and by killing it. Power loss was not tested | in place |
| DuckDB downloads and loads an extension | Automatic install and load are off on every connection; readers also cannot reach other files or the network. Tests in [`db.rs`](../crates/nosewise-store/src/db.rs) | in place |
| A catalog from another schema or embedding space | Another schema is refused. Searching with another model is refused; importing with one embeds everything again | in place |
| A catalog file changed on disk, or taken from someone else, is opened as it is | None: no hash or signature. Exchange collection files, not catalogs ([ADR 0003](adr/0003-catalog-lifecycle.md)) | not covered |
| A zero or non-finite vector poisons scores | `normalize` in [`embed.rs`](../crates/nosewise-core/src/embed.rs) refuses it; an embedder has to call it | in place |
| Queries leave the machine | The model runs locally ([ADR 0002](adr/0002-embeddings.md)). `searching_opens_no_connection` in [`programs.rs`](../crates/nosewise-jail/tests/programs.rs) runs a server where the system kills it if it makes a socket. CI has no model, so there an embedder for tests takes its place; `searching_with_the_model_opens_no_connection` has to be run by hand | in place |
| Queries kept in logs | The server logs its folder and the code of each error, to stderr, and never a query or a result, and no option changes that. Tests: `raw_protocol_with_a_slow_search`, `errors_are_logged_by_code_only`. The host may keep its own log | in place |

The agent's own provider sees its queries and our answers. A local tool cannot change that.

## 2. Download

| Threat | Check | State |
|---|---|---|
| A changed or tampered model | [`fetch`](../crates/nosewise-embed/src/fetch.rs) pins the revision, checks size and hash, and moves the folder into place whole. `BgeSmall::load` hashes every file again | in place |
| A download the user did not ask for | Only `fetch` uses the network, and nothing in the library calls it | in place |
| Redirects to another host, or an endless response | HTTPS only, also after a redirect; at most 5 redirects; reading stops at the pinned size; timeouts are set but not tested | in place |
| A malicious or replaced collection update | None. An import replaces the collection, whoever made the file | not covered |
| Rollback to an old collection or index | None. There is no signature, sequence number or publisher identity. A registry can hide its newer releases; a lockfile keeps what was installed | not covered |
| Credentials sent to a registry or mirror | None are read or sent. `Registry::open` refuses an address with a user, a password or a query, which would end up in the lockfile | in place |
| A registry reached without encryption, or a redirect to one | [`registry.rs`](../crates/nosewise-pkg/src/registry.rs) allows plain HTTP only for this machine, and then follows no redirect. HTTPS follows 5, to HTTPS only | in place |
| Endless or huge answers from a registry | Reading stops at the limit for an index or release, and at the listed size for a file | in place |
| An index made to keep the resolver busy | Limits on versions looked at, packages and bytes in [`resolve.rs`](../crates/nosewise-pkg/src/resolve.rs) and `install.rs`. Each bound holds alone; the time under a hostile registry was not measured | in place |

A signature would prove who published something, not that it is safe.

## 3. Install

What `nosewise-pkg` and `nosewise-pkg-pscat` do ([formats](packages.md)). The code is in [`crates/nosewise-pkg/src`](../crates/nosewise-pkg/src).

| Threat | Check | State |
|---|---|---|
| A package file changed after it was locked | The lockfile has the hash of the release document, which has the hash of every file. Both are checked on download, when read from the cache and while writing | in place |
| A registry changes a published release | `publish` refuses to. An install refuses it if the environment has that version from the same registry, or if it has a lockfile. A first install cannot notice | in place |
| A registry answers with another package or version | The name and version in the release document must match | in place |
| A missing dependency or a wrong PSCat version | Refused with who asked for what, also from a lockfile | in place |
| Paths with `..`, absolute or drive paths, reserved names, clashes | `check_path` and `no_clashes` in `model.rs`. Only plain files are ever written | in place |
| Archive bombs | There are no archives. Files, their sizes and their number are limited | in place |
| Dependency confusion: the same name in two registries | An environment uses one registry | in place |
| An install destroys the user's own files | It replaces only a folder with our lockfile in which every file is as installed | in place |
| A failed or killed install breaks the environment | The new folder is complete before it is swapped in. By hand, 250 installs were killed at random moments on macOS (APFS) and every environment still verified; no test repeats this, and a power cut was not tried | in place |
| A package is published with links to, or copies of, private files | `pack` refuses links, skips names with a dot in front and lists the rest. It does not look for secrets in other files | in place |
| Name squatting, and names close to a known one | None | not covered |
| A package replaces a library built into PSCat | Every path to be installed is looked up in the runtime first, and refused if it is built in | in place |
| A malicious package that is exactly what its author published | None: no review, trust list or quarantine | not covered |

## 4. Activation

| Threat | Check | State |
|---|---|---|
| The tool activates what it finds | It has no tool for that | in place |
| An agent is talked into copying a skill into its skills folder | The host's permission rules, not ours | not covered |
| A skill asks for wide permissions (`allowed-tools`) or carries scripts | Not shown to the user | not covered |
| A library redefines names another one uses | PSCat packages share one name table. One version of each package per environment (ADR 0006) reduces this and does not isolate them | not covered |

## 5. Execution

This tool runs no PostScript and no scripts. What follows is what the user's `pscat` does, from the [PSCat audit](audit/pscat-paintkit.md), section 5: 0.8.0, macOS on arm64. Linux and Windows were not tested.

- The CLI reads any file the user can read, unless given `--read-root` or `--confine-reads`.
- With `--read-root`, a `..` and a symlink leading out were refused. An absolute path outside was refused with `--confine-reads`, and over MCP; that case was not tried with `--read-root` alone.
- Every one of these tests loaded a program with `run`. Reading through `file`, fonts and images was not tested.
- Without `--confine-reads`, a `lib/artkit.ps` in the current directory replaces the built-in one, silently.
- PSCat's own docs say it is not a sandbox, that writing is off by default, and that time, step and memory limits are options. We did not test those.

| Threat | Check | State |
|---|---|---|
| A found program reads private files | Run it with `--read-root` on the environment only, with the limits above. Nothing here enforces that | not covered |
| A found program never ends or uses all memory | PSCat's limits, if the caller sets them | not covered |
| One package reads or changes another's data in the same interpreter | None: PSCat dictionaries give no protection | not covered |
| A skill's shell scripts | The host's permissions | not covered |

**We claim no isolation.** Run found code as you would run a stranger's script.

## Building this project

| Threat | Check | State |
|---|---|---|
| A dependency changes under us | `Cargo.lock` has checksums, and [`gate.sh`](../scripts/gate.sh) uses `--locked` | in place |
| A known-vulnerable crate, one from outside crates.io, or one with a licence we do not accept | The `deny` job in CI runs `cargo deny` with [`deny.toml`](../deny.toml). An unmaintained crate fails only if we name it ourselves | in place |
| A CI action is replaced | [`ci.yml`](../.github/workflows/ci.yml) pins actions by commit, and checks the hash of the one program it downloads | in place |
| CI leaks a token | `ci.yml` has read-only permissions and does not keep checkout credentials | in place |
| Memory-unsafe code of ours | `unsafe_code = "deny"` in [`Cargo.toml`](../Cargo.toml). An `allow` can override it, and DuckDB is C++ | in place |

## Keeping this true

A pull request that adds a check, or an input, updates its row here.
