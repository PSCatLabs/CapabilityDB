# Packages

A package is a folder of plain files with a `package.toml`. This page has the formats and a walkthrough; [ADR 0007](adr/0007-package-format.md) has the reasons. The types and limits in [`model.rs`](../crates/nosewise-pkg/src/model.rs) are the authority, and reading a document checks every rule.

`nosewise-pkg` is the generic library. `nosewise-pkg-pscat` is the command for PSCat libraries.

## Walkthrough

With the two packages in [`examples/packages`](../examples/packages) and pscat 0.8.0 or later on the `PATH`, or named with `--pscat`:

```sh
nosewise-pkg-pscat pack examples/packages/water            # check, list the files, change nothing
nosewise-pkg-pscat publish examples/packages/water --registry registry
nosewise-pkg-pscat publish examples/packages/lake --registry registry

nosewise-pkg-pscat install demo/lake@^0.1 --registry registry --env env
nosewise-pkg-pscat verify --env env
nosewise-pkg-pscat list --env env
nosewise-pkg-pscat prelude --env env                       # the lines that load everything
```

`install` ends with how to run a program and what the program has to load:

```
PSCAT_HOME=/path/to/env pscat --read-root /path/to/env program.ps

(lib/artkit.ps) run
(lib/paintkit.ps) run
(lib/demo-water/water.ps) run
(lib/demo-lake/lake.ps) run
```

To repeat an install, keep its `packages.lock`:

```sh
nosewise-pkg-pscat install --locked --lock packages.lock --env env2            # same files
nosewise-pkg-pscat install --locked --lock packages.lock --env env2 --offline  # from the cache alone
```

Without `--lock`, the environment's own lockfile is used, which also brings back missing files. `--registry` with `--locked` names another place to get the same files from.

To serve a registry, put its folder on any static web server.

## `package.toml`

```toml
format = "nosewise-package/1"
name = "demo/lake"
version = "0.1.0"
license = "MIT OR Apache-2.0"
summary = "A mountain lake painted at any hour of the day"
entry = "lake.ps"                                  # the file that loads the package
provided = ["lib/artkit.ps", "lib/paintkit.ps"]    # built into the runtime, in load order

[runtime]
pscat = ">=0.8.0"                                  # exactly one runtime

[dependencies]
"demo/water" = "^0.1"
```

- `license` is an SPDX expression. It is not checked.
- `provided` and `[dependencies]` may be left out. Unknown fields are errors.
- A name is `namespace/name` in `a-z` and `0-9`, up to 64 characters each, with `-` only inside the second part.
- Versions are [semver](https://semver.org) without build metadata (`+...`). Requirements use Cargo's syntax.
- Every other file in the folder belongs to the package, except names that start with a dot. Look at the list that `pack` prints before you publish: it does not search for secrets.
- Links and special files are refused.
- A path has only ASCII letters, digits and `. _ - + @`, with `/` between folders. No part starts or ends with a dot or is a name that Windows reserves. Two paths may not differ only in case.
- Limits: 64 MiB a file, 256 MiB and 4096 files a package.

## Release

A release is this JSON, which `pack --output` writes to a file. The SHA-256 of its exact bytes identifies the release.

```json
{
  "format": "nosewise-release/1",
  "package": { "format": "nosewise-package/1", "name": "demo/lake", "...": "all of package.toml" },
  "files": [ { "path": "lake.ps", "size": 16099, "sha256": "..." } ]
}
```

`package.toml` itself is not among the files, because its facts are in `package`.

## Registry

| Path | What |
|---|---|
| `index/<namespace>/<name>.json` | `{"format":"nosewise-index/1","name":"demo/lake","releases":[{"version":"0.1.0","sha256":"..."}]}` |
| `blobs/<sha256>` | Release documents and package files |

`publish` writes the index last and never changes a listed release. An address has to be `https`; plain `http` works only for this machine (`localhost`, `127.0.0.1`, `[::1]`). No password or token is ever sent.

## Choosing versions

- The newest version that fits, going back to older ones when packages disagree. Requested packages are chosen first, then the rest by name.
- A pre-release is chosen only if a requirement names one, such as `>=1.1.0-rc.1`.
- A version is passed over if this runtime is too old for it or lacks a `provided` file, or if it would close a cycle. If nothing is left, the message says who asked for what.
- A pre-release of the runtime counts as its final version, as in search. Where search answers "unknown" (`0.9.0-rc.1` for `>=0.9.0`), an install says no: write `>=0.9.0-rc.1` if the pre-release is enough.
- The work is limited, so a hostile index ends in an error.

## Environment

| Path | What |
|---|---|
| `packages.lock` | The lockfile. It also marks the folder as ours |
| `releases/<namespace>-<name>.json` | Release documents, so that `verify` needs nothing else |
| `lib/<namespace>-<name>/` | The package's files (this folder is chosen by the runtime's layer) |

```json
{
  "format": "nosewise-lock/1",
  "registry": "https://example.org/registry",
  "runtime": { "name": "pscat", "version": "0.8.0" },
  "requested": { "demo/lake": "^0.1" },
  "packages": [ { "name": "demo/water", "version": "0.1.0", "sha256": "..." } ]
}
```

- `packages` is in load order. `registry` is what the user typed: a relative folder is relative to where the command runs.
- `install` makes the environment hold exactly the named packages and what they need, and prints what it removed.
- With `--locked`, the requirements are checked again for the present runtime. Its version may differ from the locked one.
- The new folder is built beside the old one, in `.<name>.nosewise-install`, and swapped in with one system call on Linux and macOS. Where the disk or system cannot do that, two renames are used; if the process is killed between them, the next install puts the old folder back.
- An install refuses a folder with files that it did not put there, or that were edited since. It never deletes them.
- Files are not flushed to disk one by one. After a power cut, run `verify`.

## What a hash proves

That a file is the one the registry listed, not who made it or that it is safe. See the [threat model](threat-model.md).
