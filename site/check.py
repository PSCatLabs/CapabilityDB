"""Tests of the built site and its sources. `build.py --check` runs them."""

import html.parser
import re

VOID = {"area", "base", "br", "col", "hr", "img", "input", "link", "meta", "source", "wbr"}
# Attributes that make a browser load something.
LOADS = {"src", "srcset", "poster", "data", "background", "action", "formaction", "ping"}
MAX_IMAGE = 300_000
MAX_IMAGES = 8
MAX_FILM = 3_000_000

PRIVATE = {
    "a local path": r"/Volumes/|/Users/|/home/\w|/private/|/tmp/|/var/folders|[A-Z]:\\\\?Users|scratchpad",
    "an email address": r"[\w.+-]+@[\w-]+\.(?:com|org|net|io|dev)\b",
    "a token": r"gh[pousr]_\w{20}|github_pat_|sk-[A-Za-z0-9]{16}|AKIA[0-9A-Z]{12}|-----BEGIN",
}


class Page(html.parser.HTMLParser):
    def __init__(self, name):
        super().__init__()
        self.name, self.problems, self.open = name, [], []
        self.ids, self.links, self.h1, self.lang, self.title = set(), [], 0, False, False

    def bad(self, text):
        self.problems.append(f"{self.name}:{self.getpos()[0]}: {text}")

    def handle_starttag(self, tag, attrs):
        a = dict(attrs)
        if tag not in VOID:
            self.open.append(tag)
        if a.get("id"):
            if a["id"] in self.ids:
                self.bad(f"id {a['id']} is used twice")
            self.ids.add(a["id"])
        self.h1 += tag == "h1"
        self.lang |= tag == "html" and bool(a.get("lang"))
        self.title |= tag == "title"
        for key, value in a.items():
            if key in LOADS or (key in ("href", "xlink:href") and tag != "a"):
                self.links.append((value, self.getpos()[0]))
                if re.match(r"\w+:|//", value or ""):
                    self.bad(f"<{tag} {key}> loads {value}")
            if key == "style" and "url(" in (value or ""):
                self.bad("a style attribute loads something")
            if key.startswith("on"):
                self.bad(f"<{tag}> has a script in {key}")
        if tag == "a":
            href = a.get("href") or ""
            self.links.append((href, self.getpos()[0]))
            if re.match(r"\w+:|//", href) and not href.startswith("https://"):
                self.bad(f"a link that is not https: {href}")
        if tag == "img":
            if len((a.get("alt") or "").strip()) < 20:
                self.bad(f"{a.get('src')} has no useful alt text")
            if not (a.get("width") and a.get("height")):
                self.bad(f"{a.get('src')} has no size")
        if tag == "svg" and not (a.get("role") == "img" and a.get("aria-label")):
            self.bad("a drawing without role and label")

    def handle_startendtag(self, tag, attrs):
        self.handle_starttag(tag, attrs)
        if tag not in VOID:
            self.open.pop()

    def handle_endtag(self, tag):
        if tag in VOID:
            return
        if not self.open or self.open.pop() != tag:
            self.bad(f"</{tag}> does not close the tag before it")


def site(out):
    problems, pages = [], {}
    for path in sorted(out.glob("*.html")):
        text = path.read_text(encoding="utf8")
        page = pages[path.name] = Page(path.name)
        page.feed(text)
        page.close()
        if page.open:
            page.bad(f"not closed: {page.open}")
        if page.h1 != 1:
            page.bad(f"{page.h1} main headings")
        if not (page.lang and page.title):
            page.bad("no language or no title")
        if "{{" in text or "}}" in text:
            page.bad("a macro was left")
        problems += page.problems

    for name, page in pages.items():
        for link, line in page.links:
            if re.match(r"https?:|//", link):
                continue
            target, _, fragment = link.partition("#")
            if target.startswith("/"):
                problems.append(f"{name}:{line}: {link} breaks when the site is not at the root")
            elif target and not (out / target).is_file():
                problems.append(f"{name}:{line}: {link} does not exist")
            elif fragment and fragment not in pages[target or name].ids:
                problems.append(f"{name}:{line}: nothing has the id {fragment}")

    images = [p for p in (out / "img").iterdir()]
    if len(images) > MAX_IMAGES:
        problems.append(f"{len(images)} images; the limit is {MAX_IMAGES}")
    problems += [f"{p.name} is over {MAX_IMAGE} bytes" for p in images if p.stat().st_size > MAX_IMAGE]

    for path in sorted((out / "explain").iterdir()):
        limit = MAX_FILM if path.suffix == ".mp4" else MAX_IMAGE
        if path.stat().st_size > limit:
            problems.append(f"{path.name} is over {limit} bytes")
        if path.suffix != ".svg":  # the drawings are read below, as text
            problems += private(path.name, path.read_bytes().decode("latin-1"))

    for path in sorted(p for p in out.rglob("*") if p.suffix in (".html", ".css", ".js", ".svg")):
        text = path.read_text(encoding="utf8")
        problems += private(path.name, text)
        if path.suffix == ".css" and re.search(r"@import|url\(", text):
            problems.append(f"{path.name} loads something")
        if path.suffix == ".js" and re.search(r"https?:|fetch\(|XMLHttp|import\(|innerHTML|eval\(", text):
            problems.append(f"{path.name} loads something or writes HTML")
        if path.suffix == ".svg" and re.search(r"<image|<script|href=", text):
            problems.append(f"{path.name} loads something")
    return problems


def private(name, text):
    found = ((what, re.search(pattern, text)) for what, pattern in PRIVATE.items())
    return [f"{name}: {what}: {m[0]}" for what, m in found if m]


def sources(folder, name, cmd):
    """The product's name has to be in one place, and the inputs clean."""
    problems = []
    for path in sorted(folder.rglob("*")):
        inside = path.relative_to(folder)
        if inside.parts[0] in ("out", "__pycache__") or path.suffix not in (
                ".html", ".css", ".js", ".json", ".py", ".svg"):
            continue
        text = path.read_text(encoding="utf8")
        if inside.name != "check.py":
            problems += private(str(inside), text)
        if inside.name == "build.py":
            text = "".join(l for l in text.splitlines(True) if not l.startswith(("NAME = ", "CMD = ")))
        for word in (name, cmd):
            if re.search(re.escape(word), text, re.I):
                problems.append(f"{inside} has the name {word!r}; use the variable in build.py")
    return problems
