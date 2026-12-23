# pscat libraries, skills and loading rules: audit

Audited 2026-12-23. Baseline: **pscat 0.8.0 as released**. Everything marked *unreleased* comes from `main` and was read, not built.

## 0. Exact versions used

| Thing | Version / commit |
|---|---|
| Baseline binary | `pscat-0.8.0-aarch64-apple-darwin.tar.gz`, checked against the release's `SHA256SUMS`: OK. `pscat --version` prints `pscat 0.8.0` |
| Baseline source | tag `v0.8.0` = `a684c21a4d44d6e4f0463cb53ebbe90b2bc40989`. All `file:line` references below are to this tag unless stated |
| Unreleased source | `main` = `cea3fdc0f357480aefc929c267d68c99aa380f58` (2026-12-19); 59 commits ahead of v0.8.0, 2 behind |
| Local pscat checkout | `57f98c17d2e231722d0d482e44a4646e3e1d95b2` (2026-11-19), 142 behind its last-fetched origin/main. **Stale: do not import from it** |
| `pscat` on PATH | 0.7.0-rc.4, untouched |
| Plugin's cached binary | 0.7.1 (rc.1 to rc.4 are cached too) |
| PSCatLabs/pscat-mcp | `dae5b4cf925f9f16212b678e11b098f7c5274879` (2026-12-07) |

Test platform: macOS arm64 only. Linux and Windows behaviour: **not verified**.

## 1. Facts that constrain the design

1. **pscat already has a small package installer.** `pscat lib install DIR [--name NAME] | list | remove` (new in 0.7.1, `src/subcmd/lib_pkg.rs`). It copies DIR to `$PSCAT_HOME/lib/NAME/`, or the per-user data directory. It has no versions, dependencies, hashes, manifest or registry. Build on it or match its layout.
2. **No interpreter change is needed.** `PSCAT_HOME=<env>` plus files at `<env>/lib/<any/sub/path>/x.ps` makes `(lib/<any/sub/path>/x.ps) run` work from any directory, in the CLI and in `pscat-mcp`. The path may contain `@`, dots and versions if you write the files yourself; `pscat lib install` only accepts `[A-Za-z0-9_-]{1,64}`.
3. **`run` is not relative to the file doing the running.** A package finds its siblings by its full `lib/...` name, or with `currentfilename` (0.7.1+).
4. **There is no include-path list.** `$PSCAT_LIB` and `$PSCAT_HOME` are one directory each. An environment must be materialised as one tree.
5. **Built-in libraries can be shadowed** by `lib/artkit.ps` in `$PSCAT_LIB`, `$PSCAT_HOME`, the current directory or the user data directory. No warning is printed. `--confine-reads` forces the embedded copies.
6. **Libraries do not load their dependencies.** `% @requires:` lists the full ordered chain; the caller runs it. A missing one fails with a clear message (0.8.0 copies).
7. **Everything goes into the current dictionary.** Loading inside `N dict begin ... end` isolates artkit and most of paintkit, so two versions can coexist. drykit and the dry-media libraries keep state in `userdict`, so two copies of those interfere.
8. **Skills, gallery and examples are not in the release archive.** They exist only in the repo (skills also in the plugin and pscat-mcp). An importer needs the tag's source tree.
9. **Version strings are only reliable for released builds.** See §4.

## 2. Libraries (v0.8.0, 48 files)

- KB is the file size. "Needs" is the ordered load chain, without `lib/` and `.ps`.
- "Docs": *tagged* files use the `% @...` convention, *prose* files do not.
- "Defs" is column-0 `/name` lines / `@kind` tags / `@internal` tags (a regex count; it misses indented definitions).
- "Cat" is the number of rows in `pscat --capabilities`.

| File (under `lib/`) | KB | Purpose (from `%%Title`) | Needs | Docs | Defs | Cat | Public names |
|---|---|---|---|---|---|---|---|
| `apparel.ps` | 19 | two-sided (plus optional sleeve) apparel graphic template | artkit headline lettering | tagged | 33/1/29 | 1 | apmain |
| `artkit.ps` | 169 | a toolkit for generative art in PostScript | - | prose | 119/0/0 | 80 | 80 names, see catalog |
| `aspect.ps` | 5 | Functional PostScript — explicit procedure advice | functional | tagged | 11/6/4 | 6 | aop-after aop-around aop-before aop-count aop-trace aop-wrap-def |
| `dataviz.ps` | 13 | data-visualization chart library for pscat | - | prose | 19/0/0 | 0 |  |
| `drychalk.ps` | 91 | chalk on a board: the chalk preset and board dressing | artkit paintkit drykit | tagged | 87/5/79 | 5 | dcboard dcchalk dcchalkcolor dcleader dctext |
| `drycharcoal.ps` | 36 | charcoal on drykit: vine, compressed and pencil; hatching, smudging, lifting, construction lines | artkit paintkit drykit hatchkit | tagged | 27/5/18 | 5 | dhhatch dhlift dhsketch dhsmudge dhstroke |
| `drycrayon.ps` | 65 | wax crayon on paper, and a child's ways of drawing with it | artkit paintkit drykit | tagged | 48/11/34 | 11 | dybox dycolor dycolors dycrayon dyfigure dygrass dyloop dypaper dyrays dyscribble dywobble |
| `drykit.ps` | 123 | dry media core: a stick drawn across a toothed surface | artkit paintkit | tagged | 83/4/78 | 4 | dkbatch dkclip dkstroke dksurface |
| `etching.ps` | 24 | photo-to-line-etching library | - | prose | 4/0/0 | 0 |  |
| `fillkit.ps` | 27 | GIMP-style fill algorithms (plasma, solid noise, clouds, gradient shapes) | artkit | tagged | 30/4/25 | 4 | diffcloudsfill gradshapefill plasmafill solidnoisefill |
| `fonts/circuitry.ps` | 10 | /Circuitry, printed-circuit capitals | - | prose | 2/0/0 | 1 | Circuitry |
| `fonts/confetti.ps` | 8 | /Confetti, party-scatter capitals | - | prose | 2/0/0 | 1 | Confetti |
| `fonts/constellation.ps` | 8 | /Constellation, letters as star charts | - | prose | 2/0/0 | 1 | Constellation |
| `fonts/diode5.ps` | 16 | /Diode5, a 5-row LED strip font | - | prose | 2/0/0 | 1 | Diode5 |
| `fonts/diode7.ps` | 20 | /Diode7, a 7-row LED sign font | - | prose | 2/0/0 | 1 | Diode7 |
| `fonts/lapidary.ps` | 8 | /Lapidary, chiseled capitals | - | prose | 2/0/0 | 1 | Lapidary |
| `fonts/marquee.ps` | 9 | /Marquee, theater-sign bulbs | - | prose | 2/0/0 | 1 | Marquee |
| `fonts/neon.ps` | 8 | /Neon, glass-tube capitals | - | prose | 2/0/0 | 1 | Neon |
| `fonts/phosphor.ps` | 27 | /Phosphor, a video-terminal font on an 8x16 cell | - | prose | 3/0/0 | 2 | Phosphor Phosphor-Scan |
| `fonts/pinpoint.ps` | 35 | /Pinpoint-Draft, /Pinpoint-NLQ and /Pinpoint-Sparse, 9-pin dot-matrix printer fonts | - | prose | 4/0/0 | 2 | Pinpoint-Draft Pinpoint-NLQ |
| `fonts/stitchwork.ps` | 9 | /Stitchwork, cross-stitch capitals | - | prose | 2/0/0 | 1 | Stitchwork |
| `functional.ps` | 14 | Functional PostScript — explicit quotations and array combinators | - | tagged | 34/15/19 | 15 | fp-compose fp-curry fp-dip fp-each fp-field fp-filter fp-fold fp-keep fp-map fp-map-indexed fp-map2 fp-range fp-sort fp-sort-by fp-zip |
| `graph.ps` | 9 | 2D/3D function-graphing procedures for pscat | - | prose | 17/0/0 | 0 |  |
| `halftonekit.ps` | 41 | reusable halftone screens and misregistration offsets | - | tagged | 8/1/7 | 1 | halftone |
| `handscript.ps` | 14 | the /HandScript handwriting library | - | prose | 5/0/0 | 3 | HandScript hs-linecount hs-write |
| `hangul.ps` | 25 | the /HangulScript procedural jamo-composition font | - | prose | 5/0/0 | 3 | HangulScript hg-linecount hg-write |
| `hatchkit.ps` | 45 | reusable hatching and cross-hatching primitives | - | tagged | 15/1/14 | 1 | hatch |
| `headline.ps` | 29 | composition helpers for expressive headline and supporting type | artkit | tagged | 34/5/28 | 5 | hlcharink hldraw hlink hllayout hlrunink |
| `jersey.ps` | 32 | arched team name over a dominant player number | artkit | tagged | 30/4/25 | 4 | jersey jerseyarch jerseydraw jerseylayout |
| `kernel.ps` | 14 | a kernelimage and kernelarray shim for other PostScript interpreters | - | tagged | 14/0/10 | 0 |  |
| `lettering.ps` | 18 | psychedelic display lettering from outline text | artkit | tagged | 19/2/16 | 2 | psyletter psyletterpath |
| `mathkit.ps` | 144 | TeX-subset math layout to stroke skeletons | handscript strokeglyphs | tagged | 178/8/168 | 8 | mkalign mkarrow mkbrace mkframe mkmetrics mkpath mkproblems mkunderline |
| `noiseref.ps` | 13 | (no `%%Title`) PostScript reference versions of the native noise operators | - | tagged | 34/12/22 | 12 | nrfbm2 nrfbm3 nrgnoise2 nrgnoise2d nrgnoise3 nrridged2 nrridged3 nrseed nrvfbm2 nrvfbm3 nrvnoise2 nrvnoise3 |
| `pagekit.ps` | 19 | parameterized page templates for artkit | artkit (catalog only, no `@requires`) | prose | 8/0/0 | 7 | marigold pgcard pgcertificate pginvitation pgletter pgposter vellum |
| `paintkit.ps` | 594 | pressure-sensitive ribbon strokes for artkit | artkit | tagged | 176/35/142 | 35 | 35 names, see catalog |
| `printkit.ps` | 30 | woodcut, linocut, and engraving mark presets | artkit hatchkit surfacekit | tagged | 14/3/8 | 3 | engraving linocut woodcut |
| `qr.ps` | 51 | (no `%%Title`) QR code encoder and drawing | - | tagged | 43/2/41 | 2 | qrdraw qrencode |
| `released.ps` | 68 | the released-document look | artkit surfacekit | tagged | 118/7/1 | 7 | rel-note rel-page rel-page-end rel-page-start rel-paper rel-redact rel-stamp |
| `stipplekit.ps` | 16 | density-driven stippling and point-shading primitives | artkit | tagged | 5/1/3 | 1 | stipple |
| `strokeglyphs.ps` | 90 | centerline skeleton glyphs for board math | handscript | tagged | 53/5/47 | 5 | sgaxis sggrow sgmetrics sgpath sgwidth |
| `styles/psychedelic.ps` | 4 | sunbursts, wobble, and rainbow for artkit | artkit (catalog only, no `@requires`) | prose | 6/0/0 | 9 | acid blacklight blob kaleido rainbow rays sherbet spiral wavy |
| `styles/scifi.ps` | 7 | starfields, planets, and HUD chrome for artkit | artkit (catalog only, no `@requires`) | prose | 9/0/0 | 12 | glowstroke gridfloor hexfield hologram hudcorners planet planetring reticle sfworld starfield synthwave void |
| `styles/steampunk.ps` | 7 | brass, boilers, and clockwork for artkit | artkit (catalog only, no `@requires`) | prose | 6/0/0 | 9 | boiler brass gauge gear pipe plateframe rivet spmetal verdigris |
| `styles/toon.ps` | 7 | flat color, fat outlines, and comic furniture for artkit | artkit (catalog only, no `@requires`) | prose | 8/0/0 | 11 | bubble burst celfill dotfill dripbox eye latenight pastelpop saturday speedlines tnink |
| `surfacekit.ps` | 36 | paper, canvas, and print-surface textures | artkit | tagged | 20/5/14 | 5 | fiber grain misreg scuff weave |
| `typewriter.ps` | 89 | the /Typewriter font | typewriter_outlines | tagged | 124/5/1 | 6 | Typewriter tw-linecount tw-pageheight tw-set tw-setup tw-type |
| `typewriter_outlines.ps` | 90 | Courier Prime outlines for /Typewriter | - | tagged | 1/0/1 | 0 |  |
| `warp.ps` | 39 | Warp — non-affine path transforms and decorated drawing | functional aspect | tagged | 70/18/50 | 18 | wp-decorators wp-emit wp-lens wp-lift wp-path wp-perspective wp-points wp-polar wp-ripple wp-run wp-run-decorated wp-run-path wp-scale wp-shift wp-subdivide wp-swirl wp-unroll wp-warppath |

**paintkit exports** (all 35 tagged; 23 have structured parameters):
- procedures: `pigcolor pigcolors pigment pigmix pigshade pigtint pkbell pkbroad pkbrushedge pkcanvas pkcrisscross pkdab pkdry pkfan pkfeather pkflat pkliner pknib pkoil pkpaper pkpull pkribbon pkscumble pkscumblein pkspray pktap pktaper pktrowel pktrowelplane pkwash pkwet pkzigzag`
- dials: `PigmentNames Pigments pkalphaok`

**artkit exports:**
- procedures: `advect alongpath axialsh carpet chance ctext ctextctr curl2 edgefractal edgepoly ellipse ellipsearc ellipsearcn ellipsearcnrot ellipsearcrot ellipsen ellipsenrot ellipserot fd fgen fitfont frnd gasket gradfill gradfn grid hex hexgrid hgeo hop horthocircle hpoint hpolar hpoly hreflect httile jit lattice ldraw lsys mix3 ngon noise2 noiseinit oneof pal palpick pathtext radialsh rrect scarea scatter scin scpath scplaced screct shade showctr star tfblock tfcols tfflow tfwrap thome tl tpop tpush tr tri trigrid truchet walkpath`
- palettes and others: `carnival dusk ember meadow nocturne parchment stone tide`

**Totals:** 26 tagged, 22 prose. Five files have no catalog rows: `graph`, `dataviz`, `etching` (deliberate, `docs/dev/CAPABILITIES.md`, "Scope cuts"), `kernel`, `typewriter_outlines`. The main undocumented entry points there are:
- `graph`: `setframe plotfn plotparam plotpolar axes setview plotsurface axes3`
- `dataviz`: `setdvframe barchart linechart areachart setscatterframe scatterchart piechart dvaxes dvcolor`
- `etching`: `et-draw et-tonemap et-dims`
- `kernel`: `kernelimage kernelarray kernelarrays kernelcompile`

(These four lists are my reading of the column-0 definitions, not an upstream statement of public API.)

**Licence.** No per-file SPDX headers. The machine-readable source is `licenses/assets.json` (`pscat-asset-licenses/1`: ordered globs, first match wins):
- `lib/**` is `MIT OR Apache-2.0`, except `lib/typewriter_outlines.ps`, which is `OFL-1.1`.
- `gallery/*.ps` and `examples/**` are `CC0-1.0`, except four gallery pieces and two examples that are `CC0-1.0 AND (MIT OR Apache-2.0)`: `hortus`, `infinite_descent`, `ripple_range`, `woven_labyrinth`; `dataviz`, `graphing`.
- Skills fall under the catch-all, `MIT OR Apache-2.0`.

### Dependency edges

No bundled library executes `(x.ps) run` on another. Dependencies are declared, then guarded:

```
% @requires: (lib/artkit.ps) run (lib/paintkit.ps) run
/walkpath where { pop } { (drykit needs (lib/artkit.ps) run first) errordict /undefined get exec } ifelse
```

- `@requires` appears at most once per file and is already transitively closed and ordered.
- Five prose files need artkit but have no `@requires`: `pagekit` and the four `styles/*`. Only the catalog's `load` field says so (`load_sequence` in `src/capabilities.rs`).
- **Undeclared soft dependencies:** `drychalk`'s `dctext` and `dcleader` need `handscript` and `strokeglyphs`. This shows only in their `@example` (`lib/drychalk.ps:1183`, `:1292`).
- **The guard tests one sentinel name, not a version or a file.** Any definition of `/walkpath` satisfies it.
- **Fonts are a hidden dependency.** `examples/fillkit.ps` fails here with `lettering-font-not-found` and `gallery/plum_branch.ps` silently falls back to Helvetica, because the font packs are not installed (the test machine has none installed).

### Doc-comment convention

Parseable, defined in `build.rs:12-75`, documented in `docs/dev/CAPABILITIES.md`. Tags sit directly above a `/name ... def`. In a tagged file an untagged top-level name, a missing tag or an unknown `@word` fails the cargo build. Verbatim, `lib/paintkit.ps:635-646`:

```
% @kind: Procedure
% @summary: Treats the current path as a centerline and fills a variable-width ribbon along it, built on walkpath. Color comes from whatever the caller already set.
% @example: newpath ... << /Width 10 /Pressure { pktaper } >> pkribbon
% @param: /Width [points] Base width; must be > 0 (default 6)
% @param: /Pitch [points] walkpath sampling pitch; must be > 0 (default Width*0.5, capped at 6)
% @param: /Pressure [proc] {t -> mult} proc over normalized path progress; must be a procedure (pkflat/pktaper/pkbell presets ship) (default { pkflat })
% @param: /StartTaper [fraction of path progress] 0..1 fraction of progress to ramp width in from the start, independent of Pressure (default 0)
% @param: /EndTaper [fraction of path progress] 0..1 fraction of progress to ramp width out at the end, independent of Pressure (default 0)
% @param: /StartCap [name] /round, /flat, or /pointed; any other value is rejected (default /round)
% @param: /EndCap [name] /round, /flat, or /pointed; any other value is rejected (default /round)
% @param: /Jitter [points] Seeded edge displacement amount, deterministic under the caller's own N srand (default 0)
/pkribbon {
```

Tag counts at v0.8.0: `@kind`, `@summary`, `@example` 165 each; `@param` 769; `@internal` 884; `@requires` 19. `@kind` is `Procedure`, `Dial` or `Template`. Ignore lines inside `%%SelfTest: name` ... `%%EndSelfTest`, which hold test code as comments. Stack effects of positional procedures appear only in `@example`.

`artkit` (80 public rows) is a prose file: its descriptions live in Rust (`src/capabilities.rs`), so **parsing `.ps` files alone misses it. Import the catalog JSON first, then the tags.**

### Machine-readable catalog

`pscat --capabilities [--name N]... [--kind K] [--source paintkit] [--brief]`, and the MCP tool `describe_art_capabilities` (`names`, `kind`, `source`, `brief`). Both returned the same 410-row payload (compared):

- Top level: `pscat_version`, `catalog_signature` (`e7457d5e4491b0fc` here; hash of name, kind and availability only, so **it does not move when descriptions or code change**), `font_packs`, `capabilities`.
- Row: `name kind description parameters[{name,description,default}] source load example availability`.
- 0.8.0 returns 410 rows (301,616 bytes): 261 procedures, 68 fonts, 29 operators, 22 palettes, 16 Type 3 faces, 9 dials, 5 templates.
- No licence, version, dependency list or gallery link per row. `load` is a string to parse: `(lib/artkit.ps) run (lib/paintkit.ps) run`.
- It describes only libraries compiled into the binary. An installed package never appears.

`docs/STABILITY.md` defines public API as "in the catalog, or in `docs/guides/`". `@internal` names may change at any time. Rendered pixels are Experimental between releases, so **do not use image hashes across pscat versions as a compatibility test**.

## 3. Skills (v0.8.0)

`skills/` is a symlink to `plugin/skills/`: do not import it twice. Frontmatter is only `name` and `description` (no licence, version or compatibility).

| SKILL.md | Bytes | Relative references |
|---|---|---|
| `plugin/skills/pscat` | 23,743 | `references/{bands-profile,extensions,handwriting-chalk,mcp,sheets,typewriter}.md` |
| `plugin/skills/psart` | 17,074 | `references/{board-math,dry-media,paint,performance,styles-and-type}.md` |
| `plugin/skills/psviz` | 6,795 | none |
| `plugin/skills/functional-postscript` | 4,424 | none |
| `plugin-chatgpt/skills/pscat-chatgpt-setup` | 6,928 | none |
| `plugin-chatgpt/cloud/skills/{pscat,psart,psviz,functional-postscript}` | 13,324 / 5,356 / 1,630 / 882 | **not skills:** edit scripts (`<!-- cloud: sub ... -->`) that `scripts/build_chatgpt_plugin.py --remote` applies to the files above. No frontmatter. **An importer that globs `**/SKILL.md` must skip these four** |
| `.claude/skills/{work-issue,sdlcify,issue-summary,announce-release}` | n/a | repo process, not PostScript: exclude |

There is no "paintkit" skill. Painting is `psart` plus `references/paint.md` (21 KB) and `references/dry-media.md`. Links such as `](ABSOLUTE_PNG_PATH)` are placeholders, not files. References name `examples/`, `gallery/` and `docs/` paths that an installed pscat does not have (`paint.md` says so).

**Duplicates:**

| Copy | Relation to v0.8.0 |
|---|---|
| `pscat-mcp/guide/skills/*` (4 skills) | identical |
| `ArtColony/fractal_clouds/.claude/skills/{pscat,psart,functional-postscript}`, `ArtColony/childrens_book/.claude/skills/{pscat,psart}` | older copies, differ |
| `psviz` in both of those | identical |
| Installed plugin `~/.claude/plugins/synced/.../pscat~g2` and `~g3` | labelled 0.7.1, but its skills are `main`'s: all five in `~g3` match `cea3fdc0f` exactly; `~g2` differs only in `object-postscript` |

**Real skill/runtime mismatch, good for a test case:** the installed plugin 0.7.1 offers `object-postscript`, which needs `lib/oop.ps`. On its own 0.7.1 binary and on 0.8.0, `(lib/oop.ps) run` gives `undefinedfilename`. The skill's body says it is unreleased; its frontmatter does not.

**Skills and libraries elsewhere** (skimmed):

| Repo @ commit | Licence | PostScript libraries | Own skills |
|---|---|---|---|
| ArtColony/fractal_clouds `b6286f3` | CC0-1.0 | `lib/fc_*.ps`; loads siblings with `(lib/fc_x.ps) run`, some conditionally | `fractal-landscape` |
| ArtColony/childrens_book `2b02b5d` | CC0-1.0 | `lib/cb_*.ps`; `cb_kit` needs artkit and paintkit, prefixes every name `cb-` | none |
| ArtColony/vectrex `d69fd4a` | **"License pending", no reuse granted: do not import** | 8 files, loaded by `lib/vectrex.ps` | none |
| PSCatLabs/print-shop `b9bf06a` | MIT | none (5 `.ps` files) | none |
| PSCatLabs/psanim `91030b1` | MIT / Apache-2.0 | `crates/psanim/lib/pk*.ps` (12). The `pk` prefix is also paintkit's; no column-0 name clashes with paintkit by regex | `psanim` (listed at two paths) |
| PSCatLabs/psavatar `47eead1` | **no licence file at the root** | 11 | 8 |

## 4. Releases and version metadata

- Tags `vX.Y.Z[-rc.N]`; semver; pre-1.0 a minor release may break a stable surface after one release of deprecation (`docs/STABILITY.md`). Latest: **v0.8.0** (2026-12-04). Before it: 0.8.0-rc.1, 0.7.1, 0.7.0, 0.7.0-rc.1 to rc.5, 0.6.0 to 0.6.3, 0.5.x.
- Font packs are separate, calendar-versioned: `fonts-2026.10`, with `font-index.json`, `SHA256SUMS` and `{extras,cjk-thai,texgyre}-fonts-2026.10.tar.zst`. Each pscat pins one index by sha256 (`font_packs.pinned_index`). **This is an existing in-house model for index, hash and install.**
- Assets: `pscat-X.Y.Z-{aarch64,x86_64}-apple-darwin.tar.gz`, `-{aarch64,x86_64}-unknown-linux-musl.tar.gz`, `-x86_64-pc-windows-msvc.zip`, `pscat-X.Y.Z.tgz` (npm), `pscat.global.js`, a ChatGPT plugin zip, `SHA256SUMS`, `release-manifest.json` (`manifest_schema:1`, name, version, tag, **commit**, assets with sha256 and size, crate hashes).
- Darwin arm64 0.8.0 sha256: `e06ed003e4795bcc2b545e722464c68775c799b48b01a3a1ea74051958e0b877`. The archive holds `pscat`, `pscat-mcp`, `lib/`, `fonts/`, licences.
- **Libraries have no version of their own.** Their version is the pscat release. No file carries a version or minimum-runtime tag.

| Query | 0.7.0-rc.4 | 0.7.1 | 0.8.0 |
|---|---|---|---|
| `pscat --version` | `pscat 0.7.0-rc.4` | `pscat 0.7.1` | `pscat 0.8.0` |
| PostScript `revision` | undefined | 701 | 800 |
| PostScript `version` | undefined | `0.7.1` | `2017` (language level, not the release) |

**Can the string be trusted?** For released binaries, yes. Otherwise no:
- `main` still says `version = "0.7.1"` in `Cargo.toml` while containing post-0.8.0 libraries. By source, such a build would report 0.7.1 / 701 (not built).
- `revision` drops the pre-release tag, so an rc equals its final (`src/ops/level2.rs:145-150`).
- Resolver rule: compare `--version` with real semver, and also probe capabilities, for example `systemdict /currentfilename known` or whether `(lib/oop.ps) run` succeeds.

## 5. Loading semantics (tested, 0.8.0)

`$P` is the 0.8.0 binary, `$T` a scratch directory.

### Search order for a relative name (`src/paths.rs:150-166`; also `docs/guides/getting-started.md`, "Where pscat finds its files")

1. `$PSCAT_LIB/<rest>`, for names starting `lib/`
2. `$PSCAT_HOME/<name>` (old name `$PSCAT_ROOT`)
3. `./<name>`, the current directory
4. per-user data directory: `~/Library/Application Support/pscat`, `${XDG_DATA_HOME:-~/.local/share}/pscat`, `%APPDATA%\pscat`
5. the directory of the real `pscat` binary
6. the copy compiled into the binary (`lib/` only)

So a release bundle normally serves `lib/artkit.ps` **from disk beside the binary** (step 5), and the embedded copy only when that is missing or outside the read roots (`--read-root`, `--confine-reads`, MCP). The bundle's `lib/` is byte-identical to the tag's.

An absolute name is read as written. `PSCAT_TRACE_RESOURCES=1` prints which step served each file.

| Command | Result |
|---|---|
| `$P --headless ../pkg/rel.ps`, where `rel.ps` does `(x.ps) run` and both cwd and `pkg/` hold `x.ps` | loads **cwd's**; with that one removed, `undefinedfilename` |
| `$P -e "($T/pkg/x.ps) run"` | ok |
| `$P -e "(sub/s.ps) run"`, `"(../pkg/deep/y.ps) run"`, `"(link.ps) run"` (symlink out) | all ok with no sandbox flag |
| `$P -e "(artkit.ps) run"` | `undefinedfilename`: the `lib/` prefix is required |
| `PSCAT_HOME=$T/home $P -e "(lib/acme/x.ps) run"` | ok; `(acme/x.ps)` fails |
| `PSCAT_LIB=$T/a:$T/b $P ...` | `undefinedfilename`: not a path list |
| `./lib/artkit.ps` present, `$P -e "(lib/artkit.ps) run"` | the **cwd copy shadows** the built-in |
| the same with `--confine-reads` | embedded copy is used |

### Sandbox

Reads are open by default. There is no `--allow-read` on `pscat` (`unknown option`): it is a `pscat-mcp` flag. The CLI has `--read-root DIR` (repeatable) and `--confine-reads` (embedded `lib/` only). Read roots only permit reads; they are not search paths.

| Command | Result |
|---|---|
| `$P --confine-reads -e "(sub/s.ps) run"` | `undefinedfilename` |
| `$P --confine-reads -e "($T/pkg/x.ps) run"` | `invalidfileaccess` |
| `$P --read-root $T/pkg -e "($T/pkg/x.ps) run"` | ok |
| `$P --read-root $T/pkg -e "(deep/y.ps) run"` | `undefinedfilename` |
| `$P --read-root $T/cwd -e "(link.ps) run"` (symlink out of the root) | `invalidfileaccess` |
| `$P --read-root $T/cwd -e "(sub/../sub/s.ps) run"` | `invalidfileaccess`: any `..` |
| `PSCAT_HOME=$T/home $P --confine-reads -e "(lib/acme/x.ps) run"` | `undefinedfilename`: `$PSCAT_HOME` is not an implicit read root in the CLI |
| `PSCAT_HOME=$T/home $P --read-root $T/home -e "(lib/acme/x.ps) run"` | ok |
| `PSCAT_HOME=$H $P --read-root $H -e "(lib/linked/x.ps) run"`, `lib/linked` a symlink outside `$H` | `undefinedfilename` |

**A symlink farm into a content-addressed cache fails under a read root unless the cache is a read root too** (`--read-root $H --read-root $CAS`: tested, ok). Hard links and plain copies work with the one root.

**MCP.** `pscat-mcp` 0.8.0 with `PSCAT_HOME=$H` in its environment ran `(lib/@acme/wash/1.2.0/w.ps) run` with no extra flag. An absolute path elsewhere gave `invalidfileaccess`, and worked after `--allow-read DIR`. The hosted cloud server reads only the built-in `lib/` (its own description; not tested), so packages cannot be loaded there; inline the source instead.

### Loading an arbitrary package: exact command

```sh
# $H/lib/acme-washkit/main.ps and $H/lib/acme-sky/main.ps exist; app.ps runs artkit, paintkit, washkit, sky in order
PSCAT_HOME=$H PSCAT_TRACE_RESOURCES=1 $P --read-root $H --read-root $PWD --page 300x140 --lint --png app.png app.ps
```
```
pscat: resource lib/artkit.ps <- embedded
pscat: resource lib/paintkit.ps <- embedded
pscat: resource lib/acme-washkit/main.ps <- pscat-home ($H/lib/acme-washkit/main.ps)
pscat: resource lib/acme-sky/main.ps <- pscat-home ($H/lib/acme-sky/main.ps)
pscat: lint: clean
```

Setting `PSCAT_HOME` also changes where `pscat fonts install` writes; installed packs in the per-user directory are still searched (by source, `src/paths.rs`, `pack_dirs`).

**`pscat lib install`** (run against a scratch `PSCAT_HOME`): `installed lib/acme-wash: 3 files in $H/lib/acme-wash`. It keeps subdirectories and non-`.ps` files such as `package.json`, skips dotfiles and symlinks, and writes a `.pscat-lib` marker holding the source path. Limits are 64 MiB a file and 256 MiB in all (`lib_pkg.rs:82-85`, not tested). It refuses built-in names (`"paintkit" is the name of a library built into pscat`) and `a.b`, `acme/wash`, `acme-wash@1.2.0`. `list` shows hand-made trees as "not made by pscat lib install". `remove` works.

**Finding siblings** (0.7.1+): `/aw-dir currentfilename dirname def aw-dir (1.2.0/part.ps) concat run`, with `dirname` and `concat` defined by the package (code in getting-started.md). Tested ok; `currentfilename` returned `lib/acme-wash/main.ps`. Read it at load time, not inside a procedure.

### Double loading, collisions, two versions

- **Loading twice is harmless in the case tested** (artkit and paintkit each loaded twice, then `pkribbon` and `pkoil`: identical pixels). `userdict` grew 0, 119 (artkit), 296 (paintkit); running paintkit again added no names. Procedures are redefined and there is no include guard. State reset on reload: not tested.
- **Cost is small.** artkit, paintkit, drykit and drychalk together load in about 0.02 s.
- **Collisions:** by the regex count, the 48 files share only one top-level name (`pf-variant`, in four `fonts/` files). Convention is a short prefix (`pk`, `dk`, `dc`, `hs-`), but artkit owns generic names: `pal grid star tri shade hex tl tr oneof chance`. Overrides are half-effective: names a library scans as `//name` are fixed at load (redefining `/pkgetdef` or `/walkpath` afterwards did not affect `pkribbon`), while plain names are looked up at call time (redefining `/wkmaxsegs` broke `pkribbon`).
- **Two versions at once: works for artkit and paintkit strokes** (tested with `pkribbon` and `pkoil`; `pkcanvas` and `/Touch` keep `pj*` state in `userdict`, so expect the drykit problem below there). rc.4 and 0.8.0 copies were loaded into two dictionaries, and both drew on one page:
  ```
  /v4 6000 dict def v4 begin ($L4/artkit.ps) run ($L4/paintkit.ps) run end
  /v8 6000 dict def v8 begin ($L8/artkit.ps) run ($L8/paintkit.ps) run end
  v8 begin ... pkribbon end
  ```
  `userdict /pkribbon known` stays false. Pixels are identical to a plain load. **The dictionary must also be on the stack when the procedure is called:** `v8 /pkribbon get exec` without `v8 begin` fails with `undefined: wkmaxsegs`.
- **It breaks for dry media.** drykit writes `userdict /dkstate`, `/dkSurface` and others (`lib/drykit.ps:142`). Loaded in a private dictionary, drychalk still left 14 names in `userdict`. A surface set through copy A was used by copy B (identical image hash), where B alone fails with `dcchalk-needs-a-surface`.
- **Recommendation:** one version of a library per environment; report a second as a conflict.
- A 0.7.0-rc.4 paintkit ran on 0.8.0, and the 0.8.0 one on rc.4. For the test strokes, pixels depended on the binary, not on the library copy.

### Changed since 0.7

0.7.0-rc.4 gave the same results in the search-order and CLI sandbox tests above (MCP not retested). It lacks `pscat lib`, `currentfilename`, `revision`/`version`, `kernel.ps`, `warp.ps`, four fonts and the `--capabilities` filters. Its libraries lack the prerequisite guard: `(lib/paintkit.ps) run` alone "succeeds" and fails later. 0.7.1 has `pscat lib` and `currentfilename`. **Suggested minimum runtime: 0.7.1; tested baseline: 0.8.0.** (0.7.0 final not tested.)

## 6. Gallery and examples

`gallery/manifest.json` is the best existing metadata: 47 `pieces`, 44 `specimens`, 27 `libraries` (each with a title and guide path), 10 `categories`. A piece has `id title category tags libraries source render page alt blurb technique`: library links and good text for embeddings. `libraries` matches the `run` calls in the source for all 47 pieces, so an importer can trust it. Renders are in `gallery/renders/*.png`.

- **paintkit** (needs artkit): `alpine_lake evening_stream first_rain flying_white_reeds fugitive_pigments mochi_denim_blue plum_branch`, plus 22 `examples/paintkit_*_demo.ps`, roughly one per tool.
- **Dry media:** `chalkboard_lecture` (drychalk, mathkit, strokeglyphs, handscript), `crayon_drawing` (drycrayon, strokeglyphs, handscript), `lincoln_charcoal` (drycharcoal, hatchkit, etching), and `examples/{drykit,drychalk,drycrayon,drycharcoal}_specimen.ps`.
- `lincoln_charcoal` failed (`undefinedfilename` from `file`) when run outside the repo root: it reads a reference photo by a cwd-relative path. Assets need the same path treatment as libraries.
- `painters_city` and `mochi_in_oils` are not paintkit pieces, despite their names (functional and kernel).

## 7. Recommended first corpus

All rendered with 0.8.0 from an empty directory; lint clean. The machine was busy (load average about 50), so **CPU time is the useful figure**. Command form:

`$P --confine-reads --page WxH --lint --png out.png <file>`

| Entry | File, `--page` | Loads | CPU s | Wall s | Shows |
|---|---|---|---|---|---|
| ribbon | `examples/paintkit_demo.ps` 620x620 | artkit, paintkit | 0.02 | 0.06 | pressure strokes |
| watercolor | `examples/paintkit_wash_demo.ps` 620x820 | same | 0.25 | 0.49 | `pkwash`, `pkpaper` |
| oil | `examples/paintkit_oil_demo.ps` 620x760 | same | 0.21 | 0.33 | `pkoil` |
| spray | `examples/paintkit_spray_demo.ps` 620x860 | same | 0.09 | 0.11 | `pkspray` |
| gallery piece | `gallery/first_rain.ps` 760x560 | same | 0.35 | 0.41 | watercolour landscape |
| chalk | `examples/drychalk_specimen.ps` 840x1080 | + drykit, drychalk, handscript, strokeglyphs | 3.41 | 7.13 | dry media |
| crayon | `examples/drycrayon_motion_demo.ps` 840x760 | + drykit, drycrayon | 1.96 | 3.41 | dry media |

Also fine: `paintkit_broad_demo` 0.13, `paintkit_wet_demo` 0.51, `fugitive_pigments` 0.39, `drykit_specimen` 2.36, `drycharcoal_specimen` 4.07 CPU s. **Avoid in tests** (wall time, first pass): `alpine_lake` 114 s, `evening_stream` 91 s, `paintkit_loading_demo` 32 s, `paintkit_wet_pull_demo` 18 s, `crayon_drawing` 16 s, `paintkit_massing_demo` 15 s.

Libraries: `artkit paintkit drykit drychalk drycrayon hatchkit drycharcoal`. Skill: `psart` with `paint.md` and `dry-media.md`. Unrelated skill to show the core is generic: `psviz`.

Pass `--page`: a plain file's `%%BoundingBox` is ignored (with a note) unless you give `--page` or `--bbox`.

### "Package B depends on package A"

The paintkit family is compiled into every pscat, so installing it proves little: a resolver should treat those libraries as *provided by the runtime*. Three better options, all run on 0.8.0:

1. **Best technical fit: `canvas` needs `oop`; `events` needs `oop` and `canvas`** (from `main` at `cea3fdc0f`, `MIT OR Apache-2.0`, absent from 0.8.0). I installed all three with `pscat lib install`, changed the example's paths to `(lib/oop/oop.ps) run` and so on, and `examples/events_radio.ps` rendered lint clean in 0.09 CPU s. Leaving out `oop` gives `canvas needs (lib/oop.ps) run first`, a ready-made negative test. Upstream wants these in 0.9.0 (#1845), so mark them as pre-release snapshots.
2. **Best paintkit fit: `childrens_book/lib/cb_kit.ps`** (CC0, `2b02b5d`): a real third-party kit on artkit and paintkit, with every name prefixed `cb-`. It installed as `lib/cbkit/` and loaded. Its drawing procedures were not exercised.
3. **Pair for the demo in INIT §8:** a small new "effects" package on paintkit, and a second on that. The synthetic `acme-washkit` / `acme-sky` test in §5 did exactly this.

## 8. 0.9.0, unreleased (source of `main` at `cea3fdc0f`)

No tag, draft or pre-release exists; there is a 0.9.0 milestone with 47 open issues. Everything here is **unreleased** and was read, not built.

**New libraries**, all tagged, all with `@requires` and a guard:

| Library | KB | Needs | Public names |
|---|---|---|---|
| `oop` | 79 | - | 22, including `classbegin classend send self super Object` |
| `canvas` | 31 | oop | `Canvas Surface cv-failed` |
| `events` | 39 | oop canvas | `Events ev-want ev-on ev-off ev-first ev-wants` |
| `timeline` | 43 | oop | `Timeline tl-ease tl-easings` |
| `fontkit` | 59 | functional | 26 `ff-*` names |

- **`oop`, `canvas`, `events` and `timeline` are all absent from the 0.8.0 archive** and from its embedded copy (`fontkit` too): each `(lib/X.ps) run` gives `undefinedfilename`.
- All four run on the released 0.8.0 binary from disk: `canvas_frame`, `events_radio` and `timeline_board` exited 0. ArtColony/GamingDen already vendors them this way with a hand-written `lib/VENDORED.md`: a real first customer for a lockfile.
- `mathkit` changed. Every other v0.8.0 library file is byte-identical.
- **Skills:** new `object-postscript`; edits to `functional-postscript`, `pscat` (and `references/mcp.md`) and `psart/references/board-math.md`.
- **Search path, read roots for `run`, `pscat lib`:** `src/paths.rs` and `src/subcmd/lib_pkg.rs` are unchanged. `src/mcp_server.rs` is unchanged too, and `src/read_roots.rs` differs by one comment. `filenameforall` (`src/ops/file.rs`, `src/filenames.rs`) now lists an embedding host's virtual files whatever the roots say (#1407). `ops/file.rs`, `file.rs`, `interp.rs` and `host.rs` have other large changes (mostly filters, as far as I read) that were **not fully reviewed**. No new CLI option for loading.
- **`slim` cargo feature (#1715):** strips comments from embedded libraries, so doc tags are absent there. Import docs from the source or the catalog, never from an embedded copy.

**Milestone issues that bear on packaging or loading:**
- #1845: release the four live-surface libraries, and state a compatibility promise for them.
- #1771: let an embedder confine `lib/` and font lookup to embedded copies plus named directories. The search order's ambient directories harm reproducibility; the same applies to our "reproducible" claim.
- #1613: built-in `ProcSet` resources and strict categories. (On 0.8.0, `defineresource`/`findresource` for a user `ProcSet` already works in memory; loading one from disk by name was not tested.)
- #1547: `main` is the development branch, releases are cut from `release-X.Y`. This is why `main`'s version string lags.

**Consequence:** once `oop` is built in, 0.9.0's `pscat lib install` will refuse a package named `oop` (the rule covers every embedded name). Use a prefixed install name from the start.

## 9. Suggested rules for the package manager (opinion, from the facts above)

1. Materialise `<env>/lib/<ns>-<name>/...` as real files; run with `PSCAT_HOME=<env>` and `--read-root <env>`. Never write to a user's global data directory by default.
2. The resolver emits the ordered `run` prelude from `@requires` or the manifest; the guards act as a runtime check.
3. Refuse any package file that would land on an embedded `lib/` name.
4. Model `artkit`, `paintkit` and the rest as runtime-provided capabilities keyed to the exact pscat release, with hashes from the tag.
5. Record the source commit as well as the version.
6. Manifest fields with no upstream source today, to be written by us: package version, minimum pscat, soft dependencies, required font packs, `userdict` state.

## 10. Not verified

Linux and Windows; 0.7.0 final and 0.8.0-rc.1; a build of `main`; the hosted MCP server; state reset on reload; the 0.8.0 npm/WASM build's loading rules; psanim and psavatar in depth.
