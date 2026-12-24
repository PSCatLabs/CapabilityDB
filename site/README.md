# The documentation site

```sh
python3 -I site/build.py            # writes site/out, which git ignores
python3 -m http.server --bind 127.0.0.1 --directory site/out 8000
python3 -I site/build.py --check    # links, no outside resources, no private paths; part of scripts/gate.sh
```

It needs Python 3 and nothing else. The product's name is in two variables at the top of `build.py`. `.github/workflows/pages.yml` publishes `main` at <https://pscatlabs.github.io/nosewise/>.

| Path | What |
|---|---|
| `pages/` | The text, as HTML with `{{macros}}` from `build.py` |
| `diagrams.py` | Three drawings as inline SVG |
| `explain/` | Drawings by PSCat and films by psanim: the programs, and what they drew in `out/` |
| `data/` | Captured output, see below |
| `img/` | Six pictures. The two of the example packages are copied from `examples/packages` |
| `check.py` | The tests |

Tables of measurements are read from `docs/usage.md`, `eval/RESULTS.md` and `README.md` at build time. If a heading or number that a page uses is gone, the build says so.

## How `data/` was made

By `capture.py`, on 2026-12-23, macOS on an Apple M4, from this branch in a release build. CI does not run it.

```sh
cargo build --release -p {command} -p {command}-pkg-pscat   # {command} is CMD in build.py
python3 site/capture.py --bin target/release --catalog CATALOG --model MODEL --pscat PSCAT \
  pscat.jsonl rust-api-guidelines.jsonl anthropic-skills.jsonl
```

`CATALOG` holds those three collection files, which the importers wrote ([how](../docs/collection-format.md#importers)):

| Collection | Source |
|---|---|
| `pscat` | PSCat 0.8.0, `a684c21a` |
| `rust-api-guidelines` | rust-lang/api-guidelines, `97a0969c` |
| `anthropic-skills` | two skills of anthropics/skills, `719bc4d7` |

- `catalog.json`: ids, kinds, titles, licences and summaries, cut to 200 characters, or to 12 words where the importer recorded none. No file bodies.
- `answers.json`: search results in their real order, with one passage each, and two short excerpts. `bytes` is the size of the whole answer as compact JSON.
- `walkthrough.json`: the output of the package steps. Folder names of the machine became `/path/to`, and the options `--pscat` and `--cache` are left out.

The text in these files comes from the sources. It is data: `build.py` escapes all of it.

## How `explain/out/` was made

```sh
python3 -I site/explain/draw.py --pscat PSCAT --psanim PSANIM [NAME ...]
```

It needs the released pscat 0.8.0 and psanim 0.3.0, and `ffmpeg` for the films. CI does not run it, so draw again after changing a program. The drawings here are from macOS, the films from Ubuntu on GitHub.

- `kit.ps` holds the words of the drawings, `look.ps` the look of the films.
- Every drawing has four files: wide and narrow, light and dark.
- The text below a film is read from the captions in its program, so the two cannot differ.
- Before drawing, `psanim check NAME.ps --all` looks at every frame. Then look at `psanim sheet NAME.ps`.
- No measured numbers in a picture: the build cannot check them. The rarity of four words in `search.ps` is the exception, from PSCat 0.8.0.

## How `img/` was made

Programs from `gallery/` of the PSCat 0.8.0 source, all CC0-1.0 by its `licenses/assets.json` (entry `cc0-creative`), by Jerome Banks and the pscat contributors. Drawn with the released pscat 0.8.0, with an empty folder as `PSCAT_HOME`:

```sh
pscat --page 760x560 --dpi 96 --lint --png first_rain.png gallery/first_rain.ps
sips -s format jpeg -s formatOptions 78 first_rain.png --out first_rain.jpg
```

The page size is the one in each file's `%%BoundingBox`. `chalkboard_lecture` has JPEG quality 65. Fonts were the built-in ones, and pscat reported no missing font for these six.
