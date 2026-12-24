# 0001: The core reads a neutral file and knows nothing about its source

**Decision.** Importers write a `nosewise-collection/1` file ([format](../collection-format.md)). The store, ranking, CLI and MCP server read only that. `nosewise-core`, `nosewise-store`, `nosewise-embed` and `nosewise` must not depend on an importer or name PSCat, PostScript or Paintkit outside docs and test data.

**Why.** The product is a generic semantic search tool; Paintkit lookup is its first use. A file boundary makes that testable: index a collection the core has never seen, with no code change.

**Consequences.**
- `kind` and `role` are open strings. Source-specific data goes in `ext`, which is stored and returned but never interpreted.
- A procedure is a record of its library, not a resource of its own. An agent acquires the library; the procedure is the evidence that it fits.
- A collection holds one version of each resource. Several versions side by side belong to the package layer (0006).
- Importing never runs imported code.
