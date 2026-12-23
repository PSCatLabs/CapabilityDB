# Collection format: `capdb-collection/1`

A collection is a UTF-8 file with one JSON object per line. The first line is the header; the others can come in any order. The Rust types in [`collection.rs`](../crates/capdb-core/src/collection.rs) are the authority, and reading a file checks every rule below.

| `type` | What it is | Required fields |
|---|---|---|
| `collection` | Header, once, first | `format`, `id`, `title` |
| `resource` | Something to find: a skill, a library, a document | `id`, `kind`, `title`, `summary` |
| `record` | One searchable passage about a resource | `id`, `resource`, `role`, `title`, `text` |
| `content` | One file of a resource | `resource`, `path`, `media_type`, `sha256`, `bytes`, and `text` or `url` |
| `edge` | A relation between two resources | `from`, `to`, `relation`, `origin`, `evidence` |

```json
{"type":"collection","format":"capdb-collection/1","id":"kitchen","title":"Kitchen notes"}
{"type":"resource","id":"bread","kind":"document","title":"Bread","summary":"How to bake a plain loaf."}
{"type":"record","id":"bread#proving","resource":"bread","role":"section","title":"Proving","text":"Let the dough rise until it doubles.","names":["proving"]}
```

## Rules

- Unknown fields are errors. Put your own data in `ext`.
- Collection ids use `a-z 0-9 . _ -`, up to 64 characters. Resource and record ids are ASCII, up to 200 bytes, and also allow capitals and `/ # + @`, with no empty, `.` or `..` part between slashes. The full name of a resource is `collection:id`.
- An id has no version in it. Put that in `version`.
- `license` is an SPDX expression. Leave it out if the source states none; do not guess.
- `requires` lists runtimes and semver requirements, for example `{"runtime":"node","version":">=22"}`.
- Content paths are relative, use `/`, and have no `..`. `sha256` and `bytes` must match `text`. Two paths of a resource may not differ only in case. A file over 2 MiB needs a `url` in place of `text`.
- URLs are `http` or `https`.
- Titles, names and other labels are one line. No text field except a file's own `text` may have control characters other than line breaks and tabs.
- Limits on lines, lists, `ext` and the whole file are the `MAX_` constants in `collection.rs`.
- `origin` is `declared` if the source says it and `inferred` if an importer worked it out. `evidence` says where or how.
- Relations: `depends_on`, `extends`, `implements`, `complements`, `alternative_to`, `derived_from`, `compatible_with`, `example_of`.

## Writing good records

Only records are searched. The title and text are embedded together, and the model reads about 512 tokens, so split long files by heading. Put exact identifiers in `names`. Say only what the source says.

## Importers

An importer writes this file, and nothing else reads its source. Importers never run anything from a source folder.

```sh
capdb-import markdown DIR --id ID -o FILE      # a document per Markdown file
capdb-import skills DIR --id ID -o FILE        # a skill per folder with a SKILL.md
capdb-import-pscat --source TREE --capabilities JSON --revision COMMIT -o FILE
```

The first two also take `--title`, `--kind`, `--license`, `--source-url`, `--source-path` and `--revision`. State the source: without a URL, binary files are left out, since only their hash and address are stored. Warnings go to stderr and do not stop the import.

- Records stay under 350 words and an estimated 440 tokens. Sections split between paragraphs, and small ones next to each other are joined.
- Skipped with a warning: symlinks, files over 16 MiB, anything after 20,000 entries, 16 levels or 256 MiB, and files that look like secrets (`.env`, `*.pem`, private keys). Hidden files are skipped without one.
- Text over 2 MiB and binary files are kept as a hash and a URL.
- An id is the ASCII form of a path or name. It ends in a short hash if letters were lost or it was too long; the title keeps the real name.

### PSCat

`capdb-import-pscat` needs the source tree of a release and the output of its `pscat --capabilities`.

| Id | From |
|---|---|
| `library/<path under lib>` | `lib/**/*.ps`. Each public name is an `api` record, `library/paintkit#pkwash` |
| `builtin/<kind>` | Catalog entries with no library: fonts and operators |
| `example/<file stem>` | Gallery pieces, `examples/paintkit*_demo.ps` and `examples/dry*_specimen.ps` |
| `skill/<name>` | `plugin/skills/` |

- `depends_on` is `declared` if the file has an `@requires` tag, and `inferred` if only the catalog says what to load first.
- A library that is not in the catalog gets its names from its own comments. Those records have `derived_from` in `ext`.
- Licences come from `licenses/assets.json`, where the first match decides.

PSCat states no version range for a library, so `requires` is worked out, and `requires_basis` in `ext` gives the lines it rests on:

- **Lowest version.** The release that a skill states (`compiled into pscat 0.7.0 and later`), else the oldest release whose changelog names the library, else the imported release. It is never lower than for the libraries it loads. A changelog entry shows that the library was there, not that all of today's procedures were. Examples, built-ins and other skills get the imported release.
- **Highest version.** `docs/STABILITY.md` says a patch release breaks nothing stable, and that a deprecated feature stays for at least one more minor release. So 0.8.0 gives `<0.10.0`. If those lines are missing, only the imported release is claimed.

Nobody tested the libraries on the other versions.
