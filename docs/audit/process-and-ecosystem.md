# Audit: psanim process, sibling libraries, MCP servers, Agora and Speakeasy

Read 2026-12-23, against INIT.md sections 3, 9, 11 and 14. Read-only audit; nothing upstream was changed.

**How to read the evidence.** `path:line` is relative to the repository named in the heading, at the commit in the table.
**[ran]** means I ran it, on macOS arm64 only, with release binaries checked against `SHA256SUMS` (pscat 0.8.0, psanim 0.3.0).
**[not verified]** means what it says. Everything else was read from source, docs or the GitHub API.

## 0. Baseline

| Repository | Commit read | Latest release | Licence |
|---|---|---|---|
| PSCatLabs/psanim | `ca1bb5a` (main, 2026-12-19) | v0.3.0, 2026-12-17 (`ec90bdd`, on `release-0.3`) | MIT OR Apache-2.0 (GitHub's API shows only Apache-2.0) |
| PSCatLabs/pscat-mcp | `dae5b4c` (main, 2026-12-07) | v0.1.0 | MIT OR Apache-2.0 |
| PSCatLabs/psanim-mcp | `edc7210` (one README, no code) | none | none |
| PSCatLabs/psavatar | `47eead1` (local = main) | none | **none selected** (`docs/attribution.md:3`) |
| ArtColony/vectrex | `d69fd4a` (local = main) | none, no tags; "0.3.0" is self-declared | **"License pending"** (`LICENSE`) |
| PSCatLabs/Agora | `6f199f9` (main, 2026-12-15) | none | none |
| jeromebanks/speakeasy | main `93294b6`; branch `m0-iroh-spike` `74333d4` | none | none (undecided) |
| PSCatLabs/CapabilityDB | exists, public, empty when read | none | none |

- **Local psanim is 5 commits behind.** The local checkout is at `91030b1` (2026-12-14). This audit used a fresh clone of main.
- **psanim main does not look like 0.3.0.** `Cargo.toml:6` still says 0.2.0 and `CHANGELOG.md` has no 0.3.0 section, because the "brought forward to main" PR #716 is open. The plugin files on main already say 0.3.0.

### pscat version pins (baseline: 0.8.0)

| Where | Pin |
|---|---|
| psanim main and v0.3.0 | crates.io `0.8.0`, `default-features = false` (`Cargo.toml:16`) |
| psanim v0.2.0 | git `branch = "main"`; lock says **0.7.1** (superseded release) |
| psavatar | `=0.8.0` and `psanim = "=0.3.0"` (`Cargo.toml:11-12`) |
| vectrex | release tarballs by SHA-256: pscat 0.8.0, psanim 0.3.0 (`scripts/engines.sha256`) |
| pscat-mcp | git `tag = "v0.8.0"`, on main and in its release v0.1.0 (`Cargo.toml`, `Cargo.lock`). Its README (`:33-34`) and `docs/RELEASING.md:12` still say 0.7.1: stale text |

No current pin is on 0.7.x. Two traps on this machine and upstream:

- `pscat` on PATH is **0.7.0-rc.4**. Tests must name their binary and check `--version`.
- pscat's own `main` (`cea3fdc0`) says version **0.7.1** in `Cargo.toml`, though it is ahead of 0.8.0. A build from main misreports itself.

### pscat 0.9.0

**I found no published 0.9.0 pre-release.** The newest releases are v0.8.0 and v0.8.0-rc.1, there is no `v0.9*` tag, no `release-0.9` branch, and crates.io's newest version is 0.8.0. What exists is a milestone (47 open, 57 closed) and unreleased work on main. References:

- psanim `docs/pscat-integration.md:51-54` and `:137` (`v0.9.0-rc.1` there is an example, not a real tag).
- psanim #281: on main, `<< >>` with a repeated key keeps the **first** value; 0.8.0 keeps the last. This can silently change a library's behaviour. psanim #282: `host_save`/`host_restore`.
- psavatar `INIT.md:31`: "NeWS components slated for PSCat 0.9.0".
- GamingDen `docs/audit/upstream-issues.md:23,49,82` and `docs/decisions/README.md:106`.

**Libraries on pscat main but not in 0.8.0:** `oop.ps`, `canvas.ps`, `events.ps`, `timeline.ps`, `fontkit.ps`, and the skill `object-postscript`. The first four fail with `undefinedfilename` on 0.8.0 **[ran]**; `fontkit.ps` is absent from the v0.8.0 tree. A skill can therefore describe libraries the released runtime lacks. This is already happening: the Claude Code session that wrote this audit lists a `pscat:object-postscript` skill (which plugin version supplies it is [not verified]). GamingDen works around this by vendoring them at `cea3fdc0` (ADR 0003, "temporary").

## 1. psanim development process

### Rules and documents

- `AGENTS.md` only points to `CLAUDE.md` and `SDLC.md`. There is no `CONTRIBUTING`, no issue template, no PR template and no `CODEOWNERS`; `.github/` holds workflows only.
- `SDLC.md` is the policy. Its YAML frontmatter is also config read by two skills, `sdlcify` and `work-issue`, copied from pscat at `416b9341`.
- `docs/DEVELOPMENT.md` is practice and decisions; `docs/RELEASING.md` the release procedure; `docs/merge-checklist.md` the pre-merge checks.
- **Status never goes in git** (`CLAUDE.md:6`). It lives in milestones, issues and PRs. This conflicts with INIT.md section 11's task ledger, unless the ledger is GitHub issues.
- Honesty rule: "Do not claim a format, platform or number that was not run" (`CLAUDE.md:67`).
- Docs are tested: every `postscript` fence in `docs/` and `skills/` runs in the test suite (`CLAUDE.md:57`).

### Lifecycle

| Step | Rule | Source |
|---|---|---|
| Issue | Before any nontrivial code; says what done looks like; milestone Backlog | `SDLC.md:75`, `:384` |
| Branch | `feature/<N>-<slug>` or `fix/<N>-<slug>` from `origin/main` | `SDLC.md`, step 2 |
| Worktree | `../<repo folder>-issue-<N>` | `SDLC.md:87` |
| Plan | Second opinion before code | `SDLC.md:90` |
| Gate | fmt, clippy `-D warnings`, tests, FFI smoke | `SDLC.md:9` |
| PR | `Closes #N` or `Refs #N`, summary, test plan | `SDLC.md:105` |
| Review | Codex reviews every PR, batched, at most 2 rounds; deferred reviews get a label | `SDLC.md:38`, `:40`, `:117` |
| Merge | Squash only. Agents may merge; no approval required | `SDLC.md:18`, `:32` |

- **PR titles** are "area: what changed (#N)", not Conventional Commits; `cliff.toml` groups the changelog by the leading word.
- **PR bodies** in practice (#719): summary, `Closes`, measured results, public names added, test plan with ticked commands, and what was not checked.
- **Labels in use:** `priority: p0..p3`, `difficulty: easy|medium|hard`, `model: haiku|sonnet|opus`, area labels, `in-progress`, `in-review`, `codex-deferred`, `blocked-on-pscat`, `owner`.
- **Relayed approvals never count.** Only the owner approves the `release` environment and announcements (`SDLC.md:247`).
- **Branch protection (API):** one required check, `ci-ok`; 0 approvals; admins can bypass; no force-push or deletion. A `v*` tag ruleset is active, although `SDLC.md:48` still says `tag_ruleset: false`.

### CI (`.github/workflows/ci.yml`)

| Job | Line | Runs |
|---|---|---|
| `test` | 40 | fmt, clippy, cargo-nextest and doctests, FFI smoke, playground check, on Linux |
| `changes` | 124 | decides by path which platform jobs a PR needs |
| `test-macos`, `test-windows` | 185, 235 | clippy and the full suite |
| `ffi-macos`, `wasm-smoke` | 304, 351 | C and Swift hosts; Node, Chromium and WebKit |
| `msrv` | 458 | `cargo check --locked` on `rust-version` (1.88) |
| `ci-ok` | 483 | the one required check; needs all the others |

The toolchain is pinned once, in `SDLC.md:10` (1.100.1), and every workflow reads it from there. Other workflows: `release`, `pages`, `compare` (render diffs), `ci-rerun`, `cache-hygiene`.

### Release

1. Cut `release-X.Y` from main. Every `X.Y.0` needs an `-rc.N` first; a patch usually does not.
2. `scripts/release.sh` bumps versions, runs git-cliff for finals, and opens a PR against the release branch.
3. Tag the merge commit. `release.yml` runs `verify → binaries + wasm → assemble → draft → publish`.
4. `publish` waits in the `release` environment for the owner. It then publishes npm, the GitHub release, and crates.io.
5. Bring the changelog, version and plugin pin forward to main. **This step is still open for 0.3.0 (#716).**

Fixes land on main first, then `git cherry-pick -x` (`SDLC.md:324`). A published artifact is never replaced (`SDLC.md:322`).

**v0.3.0 assets:** `psanim-0.3.0-aarch64-apple-darwin.tar.gz`, `psanim-0.3.0-x86_64-unknown-linux-gnu.tar.gz`, `psanim-web-0.3.0.zip`, `psanim-0.3.0.tgz` (npm), `SHA256SUMS`. There are no signatures, and no Intel macOS, arm64 Linux or Windows binary. `psanim` and `psanim-cli` 0.3.0 are on crates.io.

### Layout

- **Workspace:** `crates/{psanim,psanim-cli,psanim-wasm,psanim-ffi}` and `hosts/linux`. Edition 2024, resolver 3, shared `[workspace.package]`. Members pin the engine exactly (`=0.2.0`). Only the engine and CLI are published.
- **pscat:** a crates.io dependency, because crates.io refuses a crate with a git dependency (`CLAUDE.md:10`, `docs/pscat-integration.md`). It is linked as a library; the `pscat` binary is never run.
- **Docs site:** Markdown in `docs/` and `skills/psanim/references/`, listed in one table (`scripts/build_site.py:163`) with sections Guide, Widgets, Libraries, Reference and Design. A custom Python script builds it; the output (`site/`) is not committed. It deploys on a final release tag, not on every push (`SDLC.md:328`). <https://pscatlabs.github.io/psanim/> returned 200.

### Skill and plugin packaging

- **One source, one committed copy.** `skills/psanim/` is the source. `plugin/skills/psanim/` is a generated copy, because Codex skips symlinks; a test fails if they differ (`scripts/sync_plugin_skill.sh`).
- **Skill shape:** `SKILL.md` (398 lines), 17 `references/*.md`, `templates/*.ps`, `examples/`. Frontmatter is `name` and `description` only: no version, licence or runtime requirement.
- **Two marketplaces:** `.claude-plugin/marketplace.json` (Claude Code) and `.agents/plugins/marketplace.json` (Codex), both pointing at `./plugin`.
- **Two manifests:** `plugin/.claude-plugin/plugin.json`, and `plugin/plugin.json` with `mcp.json`.
- **Binary:** `plugin/psanim-release` names one tag. The launcher uses an installed psanim, or downloads that release and checks it against `SHA256SUMS`.
- **The plugin installs from git main.** No release asset contains the skill, so there is no immutable skill artifact. An importer must record commit and content hash itself.

The one provenance precedent is pscat-mcp's `guide/SOURCE.json`, for vendored pscat skills: `repository`, `tag`, `version`, `commit`, `path`, `license`, `copyright`, `license_files`, `files`.

### What to adopt

pscat-mcp is the closer model for a small Rust service. It has four required checks (`fmt + clippy`, `test (ubuntu-latest)`, MSRV, `image`), an advisor review on each PR, and Codex only when the owner asks.

| Adopt now | Adopt when needed | Overkill here |
|---|---|---|
| Issue first; the three label families | Release branches and candidates, from the first public release | Codex review of every PR in wave batches |
| Branch and worktree per issue; squash merge | Owner-approved `release` environment | `sdlcify` / `work-issue` machinery and generated `SDLC.md` |
| One gate command, the same in CI and locally | macOS CI, once DuckDB or ONNX behaviour differs by platform | Render comparison, blind film review, film cache |
| Pinned toolchain; MSRV job; `--locked` | Path-filtered jobs | WASM, FFI, Swift, Playwright and npm jobs |
| A single `ci-ok` required check | Plugin with marketplaces and launcher | CI rerun and cache-hygiene workflows |
| `AGENTS.md` as the one source, `CLAUDE.md` importing it (as pscat-mcp does) | git-cliff changelog | |
| Tested doc examples; "not verified" stated in PRs | | |
| `<name>-X.Y.Z-<target>.tar.gz` with `SHA256SUMS` | | |
| MIT OR Apache-2.0; crates.io dependencies only | | |

## 2. PostScript libraries, skills and examples

### psanim

| Path | What it is |
|---|---|
| `crates/psanim/lib/pk*.ps` (12) | the libraries, below |
| `crates/psanim/catalog/*.ps` | ready-made elements (spinner, clocks, terminal, fire, ...), compiled in; used with `/x /automaton component`, then `/x << /Box [..] >> place` (`skills/psanim/references/catalog.md:11`) |
| `gallery/<name>/<name>.ps` + `README.md` | films |
| `widgets/`, `widgets/visualizers/` | live widgets and audio visualizers |
| `skills/psanim/` | the one authoring skill |

| Library | Purpose (from `crates/psanim/src/vocab.rs:24-85`) |
|---|---|
| `pkstage` | boxes and layout, themes, camera framing, spotlight |
| `pkmotion` | entrances, exits and emphasis for any drawing |
| `pktype` | text in boxes, wrapping, kinetic type, counters, captions |
| `pkdiagram` | nodes, connectors, arrows, flowing pulses, callouts |
| `pkcode` | highlighted code: typing, line focus, animated diffs |
| `pkchart` | axes, bars, lines, dots and donuts that animate between data |
| `pkink` | tapered and self-drawing strokes, gradients, radial repetition |
| `pkfigure` | a rig for cartoon characters, with a dance step from the beat |
| `pkpixel` | a pixel font for LED signs and dot-matrix printers |
| `pkaudio` | what audio visualizers share: bands, beats, silence |
| `pkphysics` | balls that fall, bounce, rest and drop into pockets |
| `pkpachinko` | pachinko games from a board described as data |

- **Loading:** `/pkmotion use`. `use` accepts only names in a table compiled into psanim (`crates/psanim/src/vocab.rs:24`, `:721`). A third-party package cannot be loaded with `use`; it needs `(path) run`.
- **Dependencies are in the source,** as `/pkstage use /pkmotion use` lines (for example `pkchart.ps:14`), and can be extracted without running code.
- **API metadata exists:** `psanim api --markdown` and `crates/psanim/src/api.rs` hold every word with its stack effect and meaning. This is the best source for procedure records.

**Released pscat 0.8.0 alone [ran]:** psanim's libraries are not pscat libraries.

| Result | Libraries |
|---|---|
| Fails to load (`use`, `strcat` or `.mine` undefined) | 9 of 12 |
| Loads, but a word I tried is undefined | `pkmotion` (`motionnames`), `pkphysics` (`worldnew` needs native `.worldnew`) |
| Loads, and the words I tried work | `pkpixel` (`pixelfont`, `pixelcols`) |

A movie fails too, at `animation`. Loading without error is not a compatibility test.

### psavatar

- **Libraries:** `lib/core.ps`, `lib/expressions.ps`, `lib/features/face.ps`, `lib/styles/*.ps`. **Characters:** `cast/<id>/{avatar.json,load.ps,model.ps,preview.png}`, some with `profile.json`.
- **Skills (8), under `skills/`:** avatar-packaging, book-illustration, character-design, expression-design, performance-direction, style-design, talking-avatar-movie, visual-review.
- **Loading:** `(cast/companion/load.ps) run`, from the repository root.
- **Runs on pscat 0.8.0 alone [ran]:** `demos/portrait.ps`, `demos/story.ps`, `examples/airmail.ps`, and an exported character package. Performances and movies need psanim.
- **`avatar.json` is a real manifest precedent.** `schemas/avatar.schema.json` (JSON Schema 2020-12) has `schema`, `asset`, `core`, `id`, `name`, `tags`, `dependencies`, `preview`, `provenance` and more. Dependencies are an ordered module list with no versions, digest or licence. `scripts/package.py` exports a self-contained folder, and checks that `load.ps` matches the descriptor exactly.

### vectrex: phosphor and vector display

This is the match for INIT.md's "animated vector display with phosphor persistence".

- **Library:** `lib/vectrex.ps` runs seven siblings (`:231-237`): `glass` (aperture, reflection, grid), `exposure` (integrates strokes over the shutter), `scatter` (light spread through the screen), `relay` (the Relay Nine font), `motion` (envelopes and trajectories for psanim), `physics` (timed beam and phosphor response), `instruments` (equal-time XY input, glyph control).
- **API:** `vx.render`, `vx.path`, `vx.dwell`, `vx.text` and others, with stack effects in `docs/api.md`. It reserves `VX`, `v.` and `vx.`.
- **Profiles:** `/mono /scope /color /laser`, and physical `/console /arcade /prism /bench /radar /terminal`.
- **Examples:** `examples/{first,physical,type}.ps` are stills; `examples/orbit.ps` and `gallery/` have films, including `gallery/physics/persistence.ps`. `gallery/manifest.json` has id, title, description, source, image, video and parameters for each.
- **No SKILL.md.** `docs/authoring-guide.md` is the nearest thing.
- **[ran]** `first.ps` and `physical.ps` render on pscat 0.8.0 alone; `orbit.ps` checks clean on psanim 0.3.0.

Search trap: **"Phosphor" in psanim and pscat is a pixel font** (`pkpixel.ps:238`, `lib/fonts/phosphor.ps`), not a persistence effect. psanim's `scope.ps` and `goniometer.ps` visualizers are only loosely related. This makes a good ambiguous query for the evaluation set.

### Path resolution and `pscat lib` [ran]

Released pscat 0.8.0 already has a small installer:

- `pscat lib install DIR [--name NAME]` copies files to `lib/NAME/` in the per-user data directory, or in `$PSCAT_HOME`. `(lib/NAME/x.ps) run` then works from any directory. `list` and `remove` exist.
- **Names** allow letters, digits, `-` and `_`, up to 64: no dots, slashes or `@`. A name matching a built-in library is refused.
- **One flat copy per name.** Reinstalling replaces it. There is no manifest, version, dependency, digest or licence; `.pscat-lib` records only the source path.
- Dotfiles and symlinks in the source are not copied (from its help text).

`lib/` search order, from `pscat --help`: `$PSCAT_LIB`, `$PSCAT_HOME`, current directory, per-user data, the binary's directory, built-in copy.

| Case | Result |
|---|---|
| vectrex installed as `lib/vectrex/` | **Fails**: it runs `(lib/glass.ps)`, not a path relative to itself |
| Two versions under two names (`acme-demo`, `acme-demo-1_2_0`) | Installs, but the second loads the **first's** files through its hardcoded path |
| `PSCAT_LIB` set to vectrex's `lib`, or `PSCAT_HOME` to a tree holding a copy of it | Works in pscat from any directory. With `PSCAT_LIB`, built-ins still load. psanim also needs `--read-root` for that directory |
| `pscat --confine-reads` | Installed packages are not readable |
| psanim 0.3.0, installed package | Fails unless `--read-root` includes the data directory |
| psanim, movie given by path | Relative names start at the **current directory**, but only the movie's own directory is readable |
| `psanim check --read-root . examples/orbit.ps` from the package root | Works |

- **A layout that works with both engines:** build a tree holding `lib/...`, run from its root, and pass `--read-root .`.
- **Relocatable libraries are possible:** `currentfilename` returned `(lib/reloc/a.ps)` inside an installed file. No library audited here uses it.
- I tested `run` only, not `file`, fonts or images. Linux and Windows are [not verified].

### Isolation

pscat #1790 ("Dictionary readonly/noaccess is not enforced") and #1791 ("executeonly/noaccess arrays and strings can still be read") are open. PostScript dictionaries therefore give no protection between packages in one interpreter. psanim programs cannot write files or use the network (`docs/security.md`).

### GamingDen: a package manifest already in use

ArtColony/GamingDen (`861f4bf`), `docs/contracts/runtime.md`, section 7, defines `manifest.toml`:

- `[package]`: `id`, `kind` (`app | game | persona | room | theme | policy`), `version`, `name`, `summary`, `tags`, `license`, `entry`
- `[requires]`: `contract`, `pscat = ">=0.8.0"`, `extensions`, `packages` (id to semver range), `services`
- `[state]`: `schema`

It has no namespace, digest or signer. It is the closest existing match to INIT.md section 7, and worth mapping onto rather than competing with.

## 3. MCP servers

There are three servers, and their names are easy to confuse.

| Server | Where | Protocol code | Transports |
|---|---|---|---|
| `pscat mcp` / `pscat-mcp` | in the pscat release tarball | `serde_json` only, according to psanim's `mcp.rs` header | stdio |
| `pscat-mcp-server` | PSCatLabs/pscat-mcp | **rmcp 3.9.0** | stdio (`serve-stdio`), Streamable HTTP at `/mcp` (`serve-http`) |
| `psanim mcp` | psanim CLI, `crates/psanim-cli/src/mcp.rs` (2129 lines) | hand-written JSON-RPC, "no MCP crate" | stdio |

**PSCatLabs/psanim-mcp is a placeholder:** two lines of README, though its description says "Rust, rmcp, Streamable HTTP + stdio".

### pscat-mcp, the pattern to copy

- **Versions:** rmcp features `server, macros, schemars, transport-io, transport-streamable-http-server`; schemars 1.2.3, axum 0.8.9, tokio 1.54.1; edition 2024, MSRV 1.89.
- **Tool layout:** all in `src/mcp.rs`. `#[tool_router]` (`:1570`) holds 11 `#[tool(name, description, output_schema, annotations)]` functions, and `#[tool_handler]` (`:2048`) the `ServerHandler`. Handlers only translate; the work is in the transport-independent `RenderService`.
- **Results:** `structuredContent` with a typed envelope (`ok`, `error`) plus a text summary. Failures set `isError`.
- **Skills are served** as resources (`pscat://guide/`) and prompts.
- **Isolation:** each render is a child process with rlimits, and seccomp on Linux.
- **Distribution:** a container image, `ghcr.io/pscatlabs/pscat-mcp:<version>`. `publish = false`; the release has no binary assets. Linux only.
- **Its git pin on pscat is not a precedent.** The comment "crates.io only has 0.6.3" is out of date; crates.io has 0.8.0.

### How they are tested

| Test | What it does |
|---|---|
| pscat-mcp `tests/mcp_stdio.rs` | a real rmcp client starts the real binary; `EXPECTED_TOOLS` pins names, titles and annotations |
| pscat-mcp `tests/eval_server.rs` + `evals/server/scenarios/*.json` (26) | the same scenarios over stdio, HTTP and, optionally, the container; no model |
| pscat-mcp `tests/eval_replay.rs` | replays recorded client traffic |
| pscat-mcp `evals/agent/` | real agents, run locally and only when the owner asks; CI runs just the offline unit tests |
| psanim `crates/psanim-cli/tests/mcp.rs` | a hand-written JSON-RPC client: handshake, each tool, jobs, sandbox refusals |

The scenario files (data, not code) suit CapabilityDB's search contract well.

## 4. Agora and Speakeasy

### Agora: documents only

There is no code, schema file, package or release: 79 files of Markdown, HTML, media, a CSV and one PostScript diagram. `PROTOCOL.md:3` says "All names below are proposed", and `CLAUDE.md` asks for review before implementation. PR #1 (architecture review) and issues #2 to #10 are open. The local `agora` folder is empty.

**Proposed** interfaces relevant here, quoted:

| Topic | Text | Source |
|---|---|---|
| Package | `bundle = {name, version, digest, signer, runtime, dependencies, requested_grants, state_schema}` | `briefs/agora-registry-brief.md:18-19` |
| Install | `resolve → verify → approve → stage → switch` | same, `:20` |
| Publication | `follow(publication, issuer_key, seed_hints)`, `fetch(manifest_digest, offset) → bytes`, `verify(manifest, signature, bytes) → artifact_ref`, `head = {publication, sequence, manifest_digest}` | `briefs/speakeasy-brief.md:18-21` |
| Provider | `"api":"commons/1"`, kind `org.agora.publication/1`, verbs `describe, follow, sync, versions, resolve, unfollow`, events `head.changed, copy.verified` | `PROTOCOL.md:10` |
| Families | Catalog (`discover, describe`), Durable subscription (`follow, sync, resolve, unfollow`), four others | `PROTOCOL.md:25-32` |
| Identity | "A public key identifies an issuer. A publication ID identifies an immutable lineage. A digest identifies bytes. Use separate fields for each." | `PROTOCOL.md:13` |
| Surface | `present`, `update`, `inspect(view_id) → {app_rev, edition, labels, actions}`, `close` | `briefs/stage-brief.md:18-21` |

Boundaries that affect us:

- "Registry distributes software. Speakeasy distributes subscribed data." (`agora-registry/DESIGN.md:28`)
- "Discovery alone can never install code." (`DESIGN.md:45`)
- "No public marketplace required" and "No public catalog".
- The open review proposes merging Registry into Speakeasy, as publication kind `app-bundle/1`. This is undecided.

**Not in Agora:**

- any implementation, or a machine-readable schema
- a widget, game or persona manifest
- keyword or semantic search over packages. Issue #8 asks for package kinds and search, and asks whether semantic search is in scope; it has no answer
- a catalog format, embeddings, or a dependency-resolution algorithm

### Speakeasy: main is documents, a branch is a prototype

Main holds only the brief and agent instructions, and says nothing is built. The branch **`m0-iroh-spike`** has a working Rust CLI, with no PR, release or licence (`publish = false`). Its last commit is from 2026-09-30.

**Implemented on that branch** (`docs/manifest-format.md`, `src/main.rs`):

| Topic | What it does |
|---|---|
| Commands | `init`, `publish`, `descriptor`, `subscribe`, `sync`, `serve`, `list`, `status`, `inspect`, `export`; JSON on stdout |
| Exit codes | 0 ok, 1 error, 2 usage, 3 verification or rejection, 4 unavailable |
| Publish | `publish --feed F --from DIR --content-type --schema --description --attr K=V` |
| Identity | Ed25519 publisher key. `FeedId = BLAKE3-derive-key("speakeasy 2026-09 feed id v1", publisher_key ‖ feed_name)` |
| Descriptor | `{"format":"speakeasy-descriptor/1","publisher","feed","feed_id","peers"}`, shared by hand |
| Manifest | canonical binary signed bytes: `feed_name`, `sequence`, `published_at`, `content_type`, `schema`, `description`, attributes, artifacts `{path, size, blake3}` |
| Update rule | higher `sequence` wins; rollback and same-sequence conflicts are rejected |
| Install | staged, re-hashed, then an atomic `current` symlink; `export` returns `current_path` and `version_path` |
| Transport | `iroh` 1.3.0, `iroh-blobs` 0.103.0 |

**What it means for a catalog feed:**

- A catalog snapshot directory could be published as it is. The payload is opaque to Speakeasy.
- Paths: ASCII `[A-Za-z0-9._+~@=,-]` components, depth 32, no case-insensitive duplicates.
- Limits: 10,000 artifacts, 4 GiB each, 16 GiB total, 64 attributes, 4096-byte text fields, 4 MiB manifest.
- Feed names: `[a-z0-9._-]`, 1 to 64.
- Hashes are **BLAKE3**; Agora examples and our release assets use SHA-256. Name the algorithm in every digest field.
- **A feed is a moving head, not an archive.** Subscribers keep the installed version and one before it. Immutable package versions need their own store, or must all be in each snapshot.

**Not there:** confidentiality, access control, freshness proof, key rotation or revocation, feed discovery, metadata search, a library API promised as stable. Transfer between machines on different networks is unverified, by its own handoff. Issues #1 to #8 are open; #1 says declared sizes do not bound the bytes transferred.

I read this branch and did not build or run it.

## 5. Constraints on the design

1. **Resolver output should be a tree, not `pscat lib install`.** Build `lib/...` under one root, run from it, and pass `--read-root .` to psanim. Offer `pscat lib install` only for relocatable packages.
2. **One version of a package per environment.** Hardcoded paths, one global name table and unenforced dictionary protection rule out more. Report a conflict instead.
3. **File collisions are a resolver error.** Existing libraries own bare names such as `lib/core.ps` and `lib/motion.ps`.
4. **Runtime requirements are needed per engine:** pscat, psanim, or pscat plus vendored libraries. Check them by running an example, not by loading the file.
5. **Test against pscat 0.8.0.** Mark `oop`, `canvas`, `events`, `timeline` and `fontkit` as unreleased.
6. **Licence is a required field, and "none" is a real value.** vectrex and psavatar grant no reuse. Index them by reference; do not redistribute their files, including in a public repository, until the owner picks a licence.
7. **Record commit and content hash for skills,** since no release contains them.
8. **Keep the publication interface our own.** The Speakeasy branch is the only running reference, and Agora's names are proposals. Static files and HTTP come first.
9. **Take pscat and psanim from crates.io or release tarballs with `SHA256SUMS`.** A git dependency blocks publishing to crates.io.

## 6. Not verified

- Anything on Linux or Windows, and any psanim render to video.
- The Speakeasy branch's tests, and pscat-mcp's tests: read, not run.
- The psanim plugin install in Claude Code or Codex.
- Whether a pscat 0.9.0 build exists somewhere other than GitHub and crates.io.
