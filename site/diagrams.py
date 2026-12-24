"""The three drawings of the site, as inline SVG.

Each is laid out twice, wide and narrow, and the style sheet shows one of them:
a wide drawing shrunk to a phone cannot be read. Colours come from style.css.
Solid lines work today, dotted ones are done by hand, dashed ones are not built.
"""

import html

LINE = 19


class Drawing:
    def __init__(self, width, height):
        self.w, self.h, self.parts = width, height, []

    def text(self, x, y, words, css="", anchor="start"):
        self.parts.append(f'<text x="{x}" y="{y}" class="{css}" text-anchor="{anchor}">{html.escape(words)}</text>')

    def box(self, x, y, w, h, title, lines=(), kind="works"):
        """A box with its text in the middle of its height."""
        self.parts.append(f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="3" class="box {kind}"/>')
        top = y + (h - LINE * (1 + len(lines))) / 2 + 14
        self.text(x + 12, top, title, "t")
        for i, line in enumerate(lines, 1):
            self.text(x + 12, top + LINE * i, line)

    def area(self, x, y, w, h, title, kind="works"):
        self.parts.append(f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="6" class="area {kind}"/>')
        self.text(x + 14, y + 25, title, "t")

    def line(self, points, kind="works", both=False):
        """A line through the points, with an arrowhead at the end."""
        d = "M" + "L".join(f"{x} {y}" for x, y in points)
        self.parts.append(f'<path d="{d}" class="line {kind}"/>')
        self.head(points[-2], points[-1], kind)
        if both:
            self.head(points[1], points[0], kind)

    def head(self, before, tip, kind):
        (a, b), (x, y) = before, tip
        n = max(abs(x - a), abs(y - b)) or 1
        u, v = (x - a) / n, (y - b) / n
        points = [(x, y), (x - 9 * u + 5 * v, y - 9 * v + 5 * u), (x - 9 * u - 5 * v, y - 9 * v - 5 * u)]
        self.parts.append(f'<path d="M{"L".join(f"{p:g} {q:g}" for p, q in points)}z" class="head {kind}"/>')

    def svg(self, css, label):
        return (f'<svg class="{css}" viewBox="0 0 {self.w} {self.h}" role="img" aria-label="{html.escape(label)}">'
                f'{"".join(self.parts)}</svg>')


JOBS = [
    ("Discovery", "What is there for my task?",
     ["One local catalog file,", "searched by meaning,", "words and names"], ["Catalog snapshots", "(M4, planned)"]),
    ("Registry", "Which releases exist?",
     ["Static files: versions and", "the hash of each release.", "There is no public one"], ["A hosted store", "(M5, idea)"]),
    ("Distribution", "How do the files get here?",
     ["From a folder or over", "HTTPS. Each file is", "checked by its hash"], ["Speakeasy feeds", "(M5, idea)"]),
]


def jobs_wide():
    d = Drawing(920, 292)
    for i, (title, question, now, later) in enumerate(JOBS):
        x = 8 + i * 330
        d.box(x, 8, 244, 62, title, [question])
        d.box(x, 96, 244, 94, "Today", now)
        d.box(x, 212, 244, 72, "Later", later, "planned")
    for x, words, kind in ((252, "by hand", "hand"), (582, "install", "works")):
        d.line([(x + 6, 39), (x + 80, 39)], kind)
        d.text(x + 41, 30, words, "small", "middle")
    return d


def jobs_narrow():
    d = Drawing(340, 748)
    for i, (title, question, now, later) in enumerate(JOBS):
        y = 6 + i * 256
        d.box(4, y, 332, 56, title, [question])
        d.box(4, y + 64, 332, 94, "Today", now)
        d.box(4, y + 166, 332, 56, "Later", [" ".join(later)], "planned")
        if i < 2:
            words, kind = (("by hand", "hand"), ("install", "works"))[i]
            d.line([(170, y + 225), (170, y + 254)], kind)
            d.text(184, y + 244, words, "small")
    return d


FIND = [("Source folder", ["Markdown, skills, ..."], "import"), ("Collection file", ["plain text, one", "object per line"], "add"),
        ("Catalog", ["passages and", "their vectors"], "search"), ("Ref and lines", ["what the agent", "sees"], None)]
GET = [("Package folder", ["files and a", "package.toml"], "publish"), ("Registry", ["hashed releases"], "install"),
       ("Environment", ["checked files and", "a lockfile"], "run"), ("Your program", ["in pscat, not", "in this tool"], None)]


def life_wide():
    d = Drawing(920, 356)
    w, step = 164, 246
    for y, name, row in ((34, "Find: the user imports, the agent searches", FIND),
                         (250, "Get: the author publishes, the user installs and runs", GET)):
        d.text(8, y - 14 if y < 100 else y + 98, name, "small")
        for i, (title, lines, verb) in enumerate(row):
            x = 8 + i * step
            d.box(x, y, w, 76, title, lines)
            if verb:
                d.line([(x + w + 5, y + 38), (x + step - 5, y + 38)])
                d.text(x + w + 41, y + 29, verb, "small", "middle")
    # From the ref down to the word "install".
    d.line([(828, 116), (828, 176), (459, 176), (459, 254)], "hand")
    d.text(474, 166, "by hand: you decide, and name the package", "small")
    return d


def life_narrow():
    d = Drawing(340, 0)
    y = 26
    for part, (name, row) in enumerate((("Find: you import, the agent searches", FIND),
                                        ("Get: the author publishes, you install and run", GET))):
        d.text(4, y - 10, name, "small")
        for title, lines, verb in row:
            d.box(4, y, 300 if part == 0 else 270, 56, title, [" ".join(lines)])
            if verb:
                gap = 24 if verb == "install" else 0
                d.line([(60, y + 59), (60, y + 85 + gap)])
                d.text(74, y + 77 + gap / 2, verb, "small")
                if gap:
                    at = y + 72 + gap / 2
                    y += gap
            y += 88
        if part == 0:
            end = y - 60
            y += 44
    d.line([(307, end), (326, end), (326, at), (138, at)], "hand")
    d.text(150, at + 17, "by hand: you decide", "small")
    d.h = y - 28
    return d


def where(d, x, y, w, hosted):
    """One of the two halves of the third drawing."""
    kind = "planned" if hosted else "works"
    inner = w - 28
    if hosted:
        d.box(x + 14, y, inner, 56, "Your agent", ["on your machine"], "works")
        d.line([(x + 60, y + 59), (x + 60, y + 107)], kind, both=True)
        d.text(x + 76, y + 78, "HTTPS, with an account:", "small")
        d.text(x + 76, y + 95, "queries leave your machine", "small")
        d.area(x, y + 110, w, 170, "A server that someone runs", kind)
        d.box(x + 14, y + 148, inner, 56, "{{name}}", ["the same three tools"], kind)
        d.box(x + 14, y + 212, inner, 56, "Shared catalog and registry", ["updated for everyone"], kind)
    else:
        d.area(x, y, w, 280, "Your machine", kind)
        d.box(x + 14, y + 38, inner, 56, "Your agent", ["starts the server itself"], kind)
        d.line([(x + 60, y + 97), (x + 60, y + 145)], kind, both=True)
        d.text(x + 76, y + 116, "stdin and stdout:", "small")
        d.text(x + 76, y + 133, "no port, no network", "small")
        d.box(x + 14, y + 148, inner, 56, "{{cmd}} serve", ["three read-only tools"], kind)
        d.box(x + 14, y + 212, inner, 56, "Catalog and model", ["files on your disk"], kind)


def hosting_wide():
    d = Drawing(920, 324)
    for x, title, hosted in ((8, "Today: local", False), (484, "Idea: a hosted store", True)):
        d.text(x, 20, title, "t")
        where(d, x, 36, 428, hosted)
    return d


def hosting_narrow():
    d = Drawing(340, 670)
    for y, title, hosted in ((0, "Today: local", False), (346, "Idea: a hosted store", True)):
        d.text(4, y + 18, title, "t")
        where(d, 4, y + 32, 332, hosted)
    return d


FIGURES = {
    "jobs": (
        jobs_wide, jobs_narrow,
        "Discovery asks what there is for a task. The registry says which releases exist. Distribution "
        "brings the files. Going from discovery to the registry is done by hand; installing goes from the "
        "registry to distribution. Below each: what it is today, and what may come later.",
        "Three jobs, kept apart. The boxes under each say how it is done today and what may come."),
    "life": (
        life_wide, life_narrow,
        "Two rows. Find: source folder, import, collection file, add, catalog, search, ref and lines. Get: "
        "package folder, publish, registry, install, environment, run, your program. A dotted line leads from "
        "the ref to install: the user decides and names the package by hand.",
        "From search to run. The dotted line is a person: no command goes from a search result to an install."),
    "hosting": (
        hosting_wide, hosting_narrow,
        "Today the agent, the server, the catalog and the model are all on one machine and talk over stdin and "
        "stdout. In a hosted store, which is an idea, the agent would reach a server with a shared catalog and "
        "registry over HTTPS, and queries would leave the machine.",
        "Where things run. The hosted store is not built."),
}


KEY = [("works", "works today"), ("hand", "by hand"), ("planned", "not built")]


def figure(key):
    wide, narrow, label, caption = FIGURES[key]
    drawn = wide().svg("for-wide", label)
    shown = "".join(f'<i class="{kind}"></i>{words}' for kind, words in KEY if f' {kind}"' in drawn)
    return (f'<figure class="drawing wide">{drawn}{narrow().svg("for-narrow", label)}'
            f'<figcaption>{html.escape(caption)}<span class="key">{shown}</span></figcaption></figure>')
