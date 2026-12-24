#!/usr/bin/env python3
"""Builds the documentation site from site/ and docs/. Standard library only, no network.

    python3 -I site/build.py            write site/out
    python3 -I site/build.py --check    build in a temporary folder and test it

Pages are HTML fragments in site/pages. `{{...}}` calls a function in MACROS.
Tables of measurements are read from the documents that hold them, and a number
quoted in a sentence has to be in its source, or the build stops.
"""

import argparse
import html
import json
import pathlib
import re
import shutil
import sys
import tempfile

NAME = "Nosewise"  # in prose
CMD = "nosewise"  # the command, and the prefix of crates and file formats

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent
sys.path.insert(0, str(HERE))  # -I leaves it out

import check  # noqa: E402
import diagrams  # noqa: E402

REPO = f"https://github.com/PSCatLabs/{NAME.lower()}"
PSCAT = "https://github.com/PSCatLabs/pscat"

# In order. The text is the link's description in the contents at the foot.
PAGES = [
    ("index", "Overview", "What it is, and what works"),
    ("start", "Start", "Build it, import, search, connect an agent"),
    ("how", "How it works", "The design and the code, in a film and drawings"),
    ("own", "Index your own", "Skills, documents, fonts, or anything else"),
    ("answers", "Answers", "Real queries with what came back, good and bad"),
    ("catalog", "Catalog", "Everything in three imported collections"),
    ("gallery", "Gallery", "Pictures painted with Paintkit"),
    ("packages", "Packages", "Install one, step by step"),
    ("measured", "Measured", "Context cost, speed and quality"),
    ("limits", "Limits and plans", "Trade-offs, roadmap and ideas"),
]

# file, title, width, height, alt, what it shows, source, author, licence
IMAGES = {
    "four-hours": (
        "examples/packages/lake/examples/four-hours.png", "One lake, four hours", 793, 623,
        "One mountain lake painted four times: large at sunset with a boat, an island and a small house, "
        "and smaller at sunrise, midday and night.",
        "The example package demo/lake. Only the hour differs between the four pictures. Its water comes from demo/water.",
        f"{REPO}/blob/main/examples/packages/lake", "examples/packages/lake/examples/four-hours.ps",
        "MIT OR Apache-2.0"),
    "morning-sail": (
        "examples/packages/water/examples/morning-sail.png", "Morning sail", 1200, 800,
        "A boat with a red sail and its broken reflection in calm water, with a buoy in spreading rings "
        "and a path of sun glints.",
        "The example package demo/water: a reflected scene, wind ripples, rings and glints.",
        f"{REPO}/blob/main/examples/packages/water", "examples/packages/water/examples/morning-sail.ps",
        "MIT OR Apache-2.0"),
    "first_rain": (
        "site/img/first_rain.jpg", "First Rain", 1013, 747,
        "A river valley in blue-grey watercolour: layered ridges under a pale sun, and dark reeds in front.",
        "Layers of one tool, pkwash: a translucent wash with a wandering edge.",
        f"{PSCAT}/blob/v0.8.0/gallery/first_rain.ps", "gallery/first_rain.ps", "CC0-1.0"),
    "alpine_lake": (
        "site/img/alpine_lake.jpg", "Alpine Lake", 1013, 747,
        "Snow-capped peaks above a still lake that reflects them, with dark evergreens on both banks.",
        "Broad brush, palette knife and wet-on-wet softening. Third in the answer to “paint calm water with reflections”.",
        f"{PSCAT}/blob/v0.8.0/gallery/alpine_lake.ps", "gallery/alpine_lake.ps", "CC0-1.0"),
    "evening_stream": (
        "site/img/evening_stream.jpg", "Evening Stream", 1013, 747,
        "An autumn evening: a stream falls over a small ledge between dark banks, past orange trees and a cabin "
        "with a lit window.",
        "Brushes loaded with several colours at once.",
        f"{PSCAT}/blob/v0.8.0/gallery/evening_stream.ps", "gallery/evening_stream.ps", "CC0-1.0"),
    "mochi_denim_blue": (
        "site/img/mochi_denim_blue.jpg", "Mochi in Denim Blue", 960, 1200,
        "A portrait of a golden Pomeranian with large dark eyes, in broad strokes on a denim-blue ground.",
        "Oil strokes, painted after a photograph.",
        f"{PSCAT}/blob/v0.8.0/gallery/mochi_denim_blue.ps", "gallery/mochi_denim_blue.ps", "CC0-1.0"),
    "fugitive_pigments": (
        "site/img/fugitive_pigments.jpg", "Fugitive Pigments", 827, 1333,
        "A poem in white italics on a night sky, under a title sprayed in orange, with a moon, a band of "
        "coloured stars and reeds.",
        "Spray, pen and dry brush around set type.",
        f"{PSCAT}/blob/v0.8.0/gallery/fugitive_pigments.ps", "gallery/fugitive_pigments.ps", "CC0-1.0"),
    "chalkboard_lecture": (
        "site/img/chalkboard_lecture.jpg", "Lecture 14", 1920, 1133,
        "A slate chalkboard in three panels with a derivation of Euler's formula and a sketch of the unit circle.",
        "Dry media: chalk handwriting and formulas, with Paintkit underneath.",
        f"{PSCAT}/blob/v0.8.0/gallery/chalkboard_lecture.ps", "gallery/chalkboard_lecture.ps", "CC0-1.0"),
}

STATUS = {
    "works": ("works", "Works today"),
    "hand": ("hand", "By hand today"),
    "planned": ("planned", "Planned"),
    "idea": ("planned", "Idea"),
}

esc = html.escape


def fail(message):
    raise SystemExit(f"site/build.py: {message}")


def read(path):
    return (ROOT / path).read_text(encoding="utf8")


def data(name):
    return json.loads(read(f"site/data/{name}.json"))


def names(text):
    return text.replace("{{name}}", NAME).replace("{{cmd}}", CMD).replace("{{CMD}}", CMD.upper())


# --- Small Markdown -------------------------------------------------------


def inline(text):
    """The inline Markdown that occurs in our tables."""
    text = esc(text, quote=False)
    text = re.sub(r"`([^`]+)`", r"<code>\1</code>", text)
    text = re.sub(r"\*\*(.+?)\*\*", r"<strong>\1</strong>", text)
    return re.sub(r"\[([^\]]+)\]\([^)]+\)", r"\1", text)


def rows_of(path, heading, nth=1):
    """The cells of the nth table under a heading of a Markdown file."""
    lines = read(path).splitlines()
    for start, line in enumerate(lines):
        if re.fullmatch(r"#+ " + re.escape(heading), line):
            break
    else:
        fail(f"{path} has no heading {heading!r} any more; a page uses its table")
    tables, current = [], None
    for line in lines[start + 1:]:
        if line.startswith("|"):
            if current is None:
                current = []
                tables.append(current)
            current.append([c.strip() for c in line.strip("|").split("|")])
        else:
            current = None
            if re.match(r"#+ ", line):
                break
    if len(tables) < nth:
        fail(f"{path} has no table {nth} under {heading!r} any more; a page uses it")
    table = tables[nth - 1]
    return table[0], table[2:]


# --- Macros ---------------------------------------------------------------


def m_src(path, label=None):
    """A link to a file of the repository."""
    if not (ROOT / path.split("#")[0]).exists():
        fail(f"a page links to {path}, which does not exist")
    return f'<a href="{REPO}/blob/main/{path}">{esc(label or path)}</a>'


def m_issue(number, label=None):
    return f'<a href="{REPO}/issues/{number}">{esc(label or "issue " + number)}</a>'


def m_q(path, text):
    """Text, usually a number, that has to be in the file named."""
    flat = " ".join(re.sub(r"[*`]", "", read(path)).split())
    if text not in flat:
        fail(f"{path} does not say {text!r} any more; correct the page that quotes it")
    return esc(text)


def m_status(kind):
    css, label = STATUS[kind]
    return f'<span class="tag {css}">{label}</span>'


def m_table(path, heading, caption, nth="1"):
    head, body = rows_of(path, heading, int(nth))
    out = [f'<div class="scroll" tabindex="0" role="region" aria-label="{esc(caption)}"><table>'
           f"<caption>{esc(caption)}</caption><thead><tr>"]
    out += [f'<th scope="col">{inline(c) or '<span class="vh">Item</span>'}</th>' for c in head]
    out.append("</tr></thead><tbody>")
    for row in body:
        cells = "".join(f'<{t}>{inline(c)}</{t[:2]}>' for t, c in
                        zip(['th scope="row"'] + ["td"] * len(row), row))
        out.append(f"<tr>{cells}</tr>")
    out.append("</tbody></table></div>")
    return "".join(out)


def m_bars():
    """Recall by kind of query on the test half, from eval/RESULTS.md."""
    _, body = rows_of("eval/RESULTS.md", "Test queries", 2)
    label = {
        "exact": "An exact name", "task": "A task in plain words", "ambiguous": "A vague request",
        "version, with an answer": "With a version limit", "paraphrase": "An oblique paraphrase",
    }
    items = []
    for row in body:
        count, recall, _ = [c.strip() for c in row[1].replace("*", "").split(",")]
        items.append((float(recall), label[row[0].replace("*", "")], count))
    items.sort(reverse=True)
    out = ['<table class="bars"><caption>PSCat test queries: share of the good answers that are among '
           'the first five (Recall@5)</caption><thead><tr><th scope="col">Kind of query</th>'
           '<th scope="col">Queries</th><th scope="col">Recall@5</th></tr></thead><tbody>']
    for recall, text, count in items:
        out.append(f'<tr><th scope="row">{esc(text)}</th><td>{count}</td><td><span class="bar">'
                   f'<span style="width:{recall * 100:.0f}%"></span></span><b>{recall:.2f}</b></td></tr>')
    return "".join(out) + "</tbody></table>"


def thousands(n):
    return f"{n:,}"


def m_bytes(path):
    """A size from site/data, such as `answers.searches.wash.bytes`."""
    name, *keys = path.split(".")
    value = data(name)
    for key in keys:
        value = value[int(key)] if isinstance(value, list) else value[key]
    return thousands(value)


def m_tokens(*paths):
    """The sum of some sizes at four bytes a token, to two digits."""
    tokens = sum(int(m_bytes(p).replace(",", "")) for p in paths) / 4
    digits = 10 ** max(len(str(int(tokens))) - 2, 0)
    return thousands(round(tokens / digits) * digits)


def m_command(key):
    return esc(command_of(data("answers")["searches"][key]))


def command_of(search):
    query = search["query"].replace('"', "")
    return " ".join([CMD, "search", f'"{query}"', *search["args"]])


def ref_code(ref):
    """A ref that may break after its separators, for narrow screens."""
    return "<code>" + re.sub(r"([:/_])", r"\1<wbr>", esc(ref)) + "</code>"


def hit_card(rank, hit):
    where = hit["path"] or ""
    if hit["lines"]:
        first, last = hit["lines"]
        where += f", line {first}" if first == last else f", lines {first}–{last}"
    needs = f'<span class="needs">needs {esc(", ".join(hit["needs"]))}</span>' if hit["needs"] else ""
    return (f'<li class="hit" value="{rank}"><p class="ref">{ref_code(hit["ref"])} '
            f'<span class="kind">{esc(hit["kind"])}</span></p>'
            f'<p class="sum">{esc(hit["summary"])}</p>'
            f'<p class="where"><span class="vh">Matched in </span>{esc(where)}{needs}</p></li>')


def m_answer(key, limit="5"):
    search = data("answers")["searches"][key]
    out = [f'<div class="answer"><p class="ask"><span class="vh">Command: </span><code>{esc(command_of(search))}</code></p>'
           '<ol class="hits">']
    out += [hit_card(i, h) for i, h in enumerate(search["hits"][:int(limit)], 1)]
    out.append("</ol>")
    if search["incompatible"]:
        out.append(f'<p class="left">{search["incompatible"]} left out: not compatible with your runtimes.</p>')
    return "".join(out) + "</div>"


def m_rank(key, ref):
    refs = [h["ref"] for h in data("answers")["searches"][key]["hits"]]
    if ref not in refs:
        fail(f"{ref} is not in the captured answer {key!r}")
    return str(refs.index(ref) + 1)


def m_read(key):
    item = data("answers")["reads"][key]
    line = f'{CMD} get {item["ref"]} {item["path"]} --lines {item["lines"]}'
    return f'<pre class="term" tabindex="0"><span class="cmd">{esc(line)}</span>\n{esc(item["text"].rstrip())}</pre>'


def m_step(key):
    step = next((s for s in data("walkthrough")["steps"] if s["id"] == key), None)
    if step is None:
        fail(f"site/data/walkthrough.json has no step {key!r}")
    line = " ".join([f"{CMD}-pkg-pscat", *step["args"]])
    end = f'\n<span class="exit">exit code {step["exit"]}</span>' if step["exit"] else ""
    return (f'<pre class="term" tabindex="0"><span class="cmd">{esc(line)}</span>\n'
            f'{esc(step["out"])}{end}</pre>')


def m_diagram(key):
    return names(diagrams.figure(key))


# file under site/explain/out: wide size, narrow size, text for those who cannot see it, caption
DRAWINGS = {
    "system": (
        (920, 400), (340, 850),
        "Sources go through an importer, which knows them, into a collection file. Past that border nothing knows the "
        "source: the file is imported into the catalog, a DuckDB file. The engine reads the catalog and asks a local "
        "model for vectors. The command line and the MCP server, which your agent talks to, both use the engine.",
        "The whole system. The collection file is the border."),
    "ranks": (
        (920, 390), (340, 690),
        "Three wordings give six ranked lists. A place in the list by meaning counts fully for the request and half for "
        "the other wordings; by words it is half of that each time. The places are added, passages are grouped by source, "
        "and the answer has up to three passages for each source. An exact name goes straight to the top. Sources known "
        "not to fit the version you named are left out and counted.",
        "How six ranked lists become one answer."),
    "swap": (
        (920, 342), (340, 560),
        "Four moments. Searches use the old catalog. A new one is built beside it while searches go on. The new one takes "
        "its place. Or the import fails: the unfinished one is thrown away and searches still use the old one.",
        "An import never touches the catalog that is in use."),
    "crates": (
        (920, 330), (340, 600),
        "At the bottom, core: the format and the ranking. On it store, embed, import and pkg. On store and embed stand "
        "the command line with the MCP server, and eval. On import stands import-pscat, on pkg stands pkg-pscat: the only "
        "two that know PSCat.",
        "Each block uses what it stands on. Names without their common prefix."),
}

# The still before a film plays, its title and its length are in the program itself.
FILMS = {"what": "What it is for", "search": "Inside one search", "index": "Index your own"}


def m_drawing(key):
    (w, h), (nw, nh), alt, caption = DRAWINGS[key]

    def source(layout, mode, media, size):
        return (f'<source media="{media}" srcset="explain/{key}-{layout}-{mode}.svg" '
                f'width="{size[0]}" height="{size[1]}">')

    dark, phone = "(prefers-color-scheme: dark)", "(max-width: 46rem)"
    return (f'<figure class="drawing wide"><picture>{source("narrow", "dark", f"{phone} and {dark}", (nw, nh))}'
            f'{source("narrow", "light", phone, (nw, nh))}{source("wide", "dark", dark, (w, h))}'
            f'<img src="explain/{key}-wide-light.svg" width="{w}" height="{h}" alt="{esc(alt)}"></picture>'
            f"<figcaption>{esc(caption)} Drawn by {m_src(f'site/explain/{key}.ps', 'this program')} in PSCat."
            f"</figcaption></figure>")


def film_text(key):
    """The headings and captions of a film, from its program, so that they cannot differ."""
    out, pattern = [], r"\(((?:[^()\\]|\\.)*)\) head\b|\[[\d.]+ [\d.]+ \(((?:[^()\\]|\\.)*)\)\]"
    for heading, line in re.findall(pattern, read(f"site/explain/{key}.ps")):
        text = esc(re.sub(r"\\(.)", r"\1", heading or line))
        if heading:
            out.append([text, []])
        else:
            out[-1][1].append(text)
    return "".join(f"<dt>{h}</dt><dd>{' '.join(lines)}</dd>" for h, lines in out)


def m_film(key):
    title = FILMS[key]
    beats = re.search(r"\[ (/title .*?)\] storyboard", read(f"site/explain/{key}.ps"), re.S)[1]
    seconds = sum(map(float, re.findall(r"/\w+ ([\d.]+)", beats))) - sum(map(float, re.findall(r"\[([\d.]+) /", beats)))
    return (f'<figure class="film wide"><video controls playsinline preload="none" width="1280" height="720" '
            f'poster="explain/{key}.jpg" aria-label="{esc(title)}: film without sound, {seconds:.0f} seconds">'
            f'<source src="explain/{key}.mp4" type="video/mp4"></video>'
            f'<figcaption><strong>{esc(title)}</strong>, {seconds:.0f} seconds, no sound. Made by '
            f"{m_src(f'site/explain/{key}.ps', 'this program')} in psanim.</figcaption>"
            f'<details><summary>The film as text</summary><dl class="facts">{film_text(key)}</dl></details></figure>')


def m_img(key):
    file, title, w, h, alt, note, url, source, licence = IMAGES[key]
    out = pathlib.PurePosixPath(file).name
    author = "Jerome Banks and the pscat contributors"
    return (f'<figure class="pic"><img src="img/{out}" width="{w}" height="{h}" alt="{esc(alt)}" loading="lazy">'
            f'<figcaption><strong>{esc(title)}</strong> {esc(note)} '
            f'<span class="credit"><a href="{url}"><code>{esc(source)}</code></a>, {author}, {licence}</span>'
            f"</figcaption></figure>")


def m_band(key, caption):
    """A wide strip of a picture. The whole picture is in the gallery."""
    file, title, w, h, alt, _, url, source, licence = IMAGES[key]
    out = pathlib.PurePosixPath(file).name
    return (f'<figure class="pic band wide"><img src="img/{out}" width="{w}" height="{h}" alt="{esc(alt)}">'
            f'<figcaption>{esc(caption)} <a href="{url}"><code>{esc(source)}</code></a>, {licence}.'
            f"</figcaption></figure>")


def m_catalog():
    out = []
    for c in data("catalog")["collections"]:
        source = f'<a href="{esc(c["url"])}">{esc(c["url"].removeprefix("https://github.com/"))}</a>'
        out.append(f'<section class="shelf" id="c-{esc(c["id"])}" data-collection="{esc(c["id"])}">'
                   f'<h2>{esc(c["title"])}</h2><p class="from"><code>{esc(c["id"])}</code>: '
                   f'{len(c["resources"])} resources, {thousands(c["records"])} searchable passages. From {source} at '
                   f'<code>{esc(c["revision"][:8])}</code>.</p><ul class="cards">')
        for r in c["resources"]:
            licence = esc(r["license"]) if r["license"] else "no licence recorded"
            title = "" if r["title"] == r["id"].split("/", 1)[-1] else f'<strong>{esc(r["title"])}</strong> '
            out.append(f'<li data-kind="{esc(r["kind"])}"><p class="ref">{ref_code(c["id"] + ":" + r["id"])} '
                       f'<span class="kind">{esc(r["kind"])}</span></p><p class="sum">{title}{esc(r["summary"])}</p>'
                       f'<p class="where">{licence}</p></li>')
        out.append("</ul></section>")
    return "".join(out)


def m_filters():
    collections = data("catalog")["collections"]
    kinds = sorted({r["kind"] for c in collections for r in c["resources"]})
    options = lambda values: "".join(f'<option value="{esc(v)}">{esc(v)}</option>' for v in values)
    total = sum(len(c["resources"]) for c in collections)
    return (f'<form id="filter" hidden><label class="grow">Text <input type="search" name="text" '
            f'autocomplete="off" spellcheck="false"></label>'
            f'<label>Collection <select name="collection"><option value="">all</option>'
            f'{options(c["id"] for c in collections)}</select></label>'
            f'<label>Kind <select name="kind"><option value="">all</option>{options(kinds)}</select></label>'
            f'<p id="count" role="status">{total} of {total}</p></form>'
            f"<noscript><p>The filter needs JavaScript. The whole list is below, and your browser can search the page.</p></noscript>")


def m_total(what):
    collections = data("catalog")["collections"]
    if what == "resources":
        return thousands(sum(len(c["resources"]) for c in collections))
    return thousands(sum(c[what] for c in collections))


MACROS = {k[2:]: v for k, v in list(globals().items()) if k.startswith("m_")}


def expand(text, page):
    def call(match):
        name, *args = match[1].split("|")
        if name not in MACROS:
            fail(f"{page}: no macro {name!r}")
        return MACROS[name](*args)

    return re.sub(r"\{\{([a-z]+(?:\|[^{}]*)?)\}\}", call, names(text))


# --- Pages ----------------------------------------------------------------


def page_html(slug, label, _):
    source = names(read(f"site/pages/{slug}.html"))
    head, body = source.split("\n---\n", 1)
    meta = dict(line.split(": ", 1) for line in head.splitlines())
    title = NAME if slug == "index" else f"{meta['title']} · {NAME}"

    def links(described):
        out = []
        for s, l, d in PAGES:
            here = ' aria-current="page"' if s == slug else ""
            extra = f" <span>{esc(d)}</span>" if described else ""
            out.append(f'<li><a href="{s}.html"{here}>{esc(l)}</a>{extra}</li>')
        return "".join(out)

    script = '\n<script src="filter.js" defer></script>' if slug == "catalog" else ""
    return f"""<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{esc(title)}</title>
<meta name="description" content="{esc(meta['description'])}">
<meta name="color-scheme" content="light dark">
<link rel="icon" href="icon.svg" type="image/svg+xml">
<link rel="stylesheet" href="style.css">{script}
</head>
<body class="p-{slug}">
<a class="skip" href="#main">Skip to the text</a>
<header class="top">
<a class="brand" href="index.html">{NAME}</a>
<nav aria-label="Pages"><ul>{links(False)}</ul></nav>
<a class="to-contents" href="#contents">Contents</a>
</header>
<main id="main">
{expand(body, slug)}
</main>
<footer id="contents">
<nav aria-label="Contents"><h2>Contents</h2><ul>{links(True)}</ul></nav>
<p>Nothing is released yet. The source is at <a href="{REPO}">{REPO.removeprefix("https://")}</a>, under MIT or
Apache-2.0. Imported text and pictures keep their own licences. This site loads nothing from other hosts and
counts no visitors.</p>
</footer>
</body>
</html>
"""


def build(out):
    if out.exists():
        # Only ever our own folder: it has to hold the page we write.
        if any(out.iterdir()) and not (out / "index.html").exists():
            fail(f"{out} is not a folder that this script made")
        shutil.rmtree(out)
    (out / "img").mkdir(parents=True)
    for page in PAGES:
        (out / f"{page[0]}.html").write_text(page_html(*page), encoding="utf8")
    for name in ("style.css", "filter.js", "icon.svg"):
        shutil.copyfile(HERE / name, out / name)
    for file, *_ in IMAGES.values():
        shutil.copyfile(ROOT / file, out / "img" / pathlib.PurePosixPath(file).name)
    (out / "explain").mkdir()
    for key in DRAWINGS:
        for kind in ("wide-light", "wide-dark", "narrow-light", "narrow-dark"):
            shutil.copyfile(HERE / f"explain/out/{key}-{kind}.svg", out / f"explain/{key}-{kind}.svg")
    for key in FILMS:
        for kind in ("mp4", "jpg"):
            shutil.copyfile(HERE / f"explain/out/{key}.{kind}", out / f"explain/{key}.{kind}")
    # Pages would otherwise run Jekyll over the files.
    (out / ".nojekyll").touch()


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--check", action="store_true", help="build in a temporary folder and test it")
    if p.parse_args().check:
        with tempfile.TemporaryDirectory() as tmp:
            out = pathlib.Path(tmp) / "out"
            build(out)
            problems = check.site(out) + check.sources(HERE, NAME, CMD)
        if problems:
            fail("\n  " + "\n  ".join(problems))
        print(f"site: {len(PAGES)} pages, no problems")
    else:
        build(HERE / "out")
        print(f"wrote {HERE / 'out' / 'index.html'}")


if __name__ == "__main__":
    main()
