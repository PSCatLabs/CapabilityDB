# 0007: Packages are lists of hashed files in a static registry

**Context.** [ADR 0006](0006-package-layer.md) keeps installation apart from search. PostScript is the first ecosystem, not the only one: `nosewise-pkg` knows nothing about it, and `nosewise-pkg-pscat` adds the runtime and the folder layout.

**Decision.**
- **Manifest:** `package.toml` beside the sources, written by the author: `format = "nosewise-package/1"`, `name = "namespace/name"`, `version`, `license`, `summary`, `[runtime]` and `[dependencies]` with version requirements, `entry`, and the files that the runtime itself has to provide, in load order.
- **Names:** lower-case ASCII letters, digits and `-`; no `-` in a namespace. Otherwise `a-b/c` and `a/b-c` would share the folder `a-b-c`.
- **Release:** a JSON document with the manifest's facts and each file's path, size and SHA-256. The SHA-256 of that document identifies the release. Published releases never change.
- **No archives.** Files are stored by hash. There is nothing to unpack, so no archive bombs and no paths decided by an archive.
- **Registry:** static files, `index/<namespace>/<name>.json` and `blobs/<sha256>`, in a folder or behind an HTTPS address. It needs no server program. An environment uses exactly one registry, so a public package cannot replace a private one with the same name.
- **Resolver:** our own, small and backtracking: newest version first, pre-releases only when asked for, one version of each package. The result does not depend on order. Explains a conflict by naming who asked for what.
- **Lockfile:** registry, runtime version, and for each package its version and release hash. Installing from it needs no resolving, and no network if the cache is full.
- **Install:** build a complete new folder of real files, check every hash, then swap it in. Nothing in a package is run.

Details that this record leaves open are in [packages.md](../packages.md).

**Consequences.**
- One request for each file is slower than one archive. Packages are small, and equal files are stored once.
- A hash proves that a file is the one the registry listed, not who made it. Signatures wait for M4.
- The registry's index can hide or withhold releases, and a first install trusts it. The lockfile protects every later one.
- Dependency cycles are refused, because the load order would be undefined.
- `pubgrub` gives better conflict messages but is MPL-2.0 (#16). It can replace the resolver without changing any format.
