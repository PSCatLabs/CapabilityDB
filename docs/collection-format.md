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
