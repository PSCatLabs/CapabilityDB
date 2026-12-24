# Architecture

For agents and developers who are about to change something. The same with drawings and a film: [the website](https://pscatlabs.github.io/nosewise/how.html). How to use the tool is in [usage.md](usage.md); why it is built this way is in the [decisions](adr).

```
source ──importer──▶ collection file ──import──▶ catalog ──▶ engine ──▶ CLI
(never run)          nosewise-collection/1          DuckDB        │   └───▶ MCP server (stdio, read-only)
                                                 model ────────┘

package folder ──publish──▶ registry ──install──▶ environment ──▶ run by the user, not by us
                            static files          files + lockfile
```

The two rows share no data, and only the version check and text clean-up of `nosewise-core`. Search does not know about packages, and nothing goes from a hit to an install by itself.

| Crate | Job | Uses |
|---|---|---|
| `nosewise-core` | Types and rules: collection format, `Embedder`, BM25 and rank fusion, requests and answers | none of ours |
| `nosewise-store` | The catalog: import, exact vector scan, filters, evidence | core |
| `nosewise-embed` | bge-small with candle; the only network code of the search half, in `fetch` | core |
| `nosewise` | `Engine`, with the command line and the MCP server on top | core, store, embed |
| `nosewise-import`, `nosewise-import-pscat` | Sources to collection files | core; the second also uses the first |
| `nosewise-jail` | Tests that searching opens no connection and importers start no process: the system kills a program that tries | core and store, only in tests |
| `nosewise-eval` | Ranking measured on labelled queries | core, store, embed |
| `nosewise-pkg` | Package formats, registry, resolver, install | a little of core |
| `nosewise-pkg-pscat` | The command for PSCat libraries: runtime version, folder layout | pkg |

## One search

1. The request is checked: length, limits, known collections and kinds.
2. The model embeds the query and each other wording of it. The catalog has to be in the same `Space`, or it is an error.
3. The store ranks resources by their best record, once by cosine and once by BM25, and fuses the ranks. Words weigh half, and so do the lists of the other wordings. An exact name comes first.
4. Resources known not to fit `runtimes` are left out and counted. Unknown is shown, not hidden.
5. Each hit gets up to three records as evidence, with path and lines. The answer is cut to its size limit and says so.

## Rules that hold everywhere

- **Generic core.** Names of a source appear only in `*-pscat` crates, docs and test data. The gate checks this. Source-specific facts go in `ext`, which is returned and never interpreted.
- **The file is the boundary.** Importers write collection files; nothing else reads a source. A new kind of source is a new importer and no change elsewhere.
- **Replace, never edit.** The catalog and an environment are each built whole beside the old one and swapped in. A failure leaves the old one.
- **Untrusted text stays data.** Every reader has limits. The server returns text and has no tool that writes or runs.
- **One engine.** CLI `--json` and the MCP tools give the same answers and error codes. Change the types in `nosewise-core/src/search.rs`, not one of the two.

## Where to change what

| To change | Look at | Then |
|---|---|---|
| Ranking | `nosewise-core/src/rank.rs`, `nosewise-store` | Run `nosewise-eval` on the tuning queries; see [eval](../eval/README.md) |
| What a source gives | its importer | Import again; ids are used by `eval/refs` |
| A tool's fields | `nosewise-core/src/search.rs` | Update the sizes in [usage.md](usage.md) |
| A package format | `nosewise-pkg/src/model.rs` | Update [packages.md](packages.md) |
| Any check on input | the code | Update its row in the [threat model](threat-model.md) |
| The website | [`site/`](../site/README.md) | `python3 -I site/build.py --check` |

Not built: portable catalog snapshots, signatures, a public registry, a hosted store.
