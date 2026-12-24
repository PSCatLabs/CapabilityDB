# CapabilityDB

*Working name; it will change.*

A generic, local-first semantic search tool for agents, served over MCP
(retrieval-augmented generation as an MCP server). Point it at a collection,
and an agent can search it by intent and fetch only what its task needs,
instead of carrying everything in its context.

A collection can hold documents, skills, MCP tool descriptions or code
libraries. The search core knows nothing about any of them in particular.

The first application is Paintkit skill lookup: finding the right painting
skill, library or example in [PSCat](https://github.com/PSCatLabs/pscat). It is
built on the generic tool, as a collection plus an importer.

## Status

**Search works as a library; the CLI and MCP server are in review.** The
[collection format and its importers](docs/collection-format.md), the local
model and the catalog are in place, and search quality is
[measured](eval/RESULTS.md). The [package manager](docs/packages.md) for PSCat
libraries works too, but there is no public registry. Work is tracked in the
[issues](https://github.com/PSCatLabs/CapabilityDB/issues).

| Milestone | Scope |
|---|---|
| M0 | Audit, architecture decisions, schemas, threat model |
| M1 | Generic semantic search: CLI and MCP server, with Paintkit lookup as the first collection |
| M2 | PostScript packages: manifest, resolver, cache, lockfile, verified install |
| M3 | Retrieval evaluation, security tests, CI, documentation site |
| M4 | Portable catalog snapshots, offline search, atomic updates |
| M5 | Agora, Speakeasy, visual discovery, hosted store |

## Licence

MIT or Apache-2.0, at your option. Imported resources keep their own licences.
