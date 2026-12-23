# CapabilityDB

*Working name; it will change.*

A local-first registry that lets an agent search for a capability by intent (a
skill, an MCP tool, a PostScript library) and fetch only what its task needs,
instead of carrying every name and schema in its context.

The first corpus is Paintkit and the other PostScript libraries and skills of
[PSCat](https://github.com/PSCatLabs/pscat). The discovery core is meant to be
generic and not depend on PSCat.

## Status

**Nothing is implemented yet.** The project is in its audit and design phase
(M0). Work is tracked in the
[issues](https://github.com/PSCatLabs/CapabilityDB/issues).

| Milestone | Scope |
|---|---|
| M0 | Audit, architecture decisions, schemas, threat model |
| M1 | Discovery: CLI and MCP server over a local catalog |
| M2 | PostScript packages: manifest, resolver, cache, lockfile, verified install |
| M3 | Retrieval evaluation, security tests, CI, documentation site |
| M4 | Portable catalog snapshots, offline search, atomic updates |
| M5 | Agora, Speakeasy, visual discovery, hosted store |

## Licence

MIT or Apache-2.0, at your option. Imported resources keep their own licences.
