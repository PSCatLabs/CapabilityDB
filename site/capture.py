#!/usr/bin/env python3
"""Makes the files in site/data. Run by hand, never by the site build.

It needs the built programs, a catalog, the collection files and pscat, which
CI does not have. See site/README.md for the command.
"""

import argparse
import json
import pathlib
import subprocess
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent
DATA = HERE / "data"

SUMMARY_CHARS = 200
# Where a source states no licence, only this many words of its summary.
UNLICENSED_WORDS = 12

SPECKS = "nothing but specks, crowded together in the shadows and sparse in the light"

# id, query, extra arguments, how many hits to keep
QUERIES = [
    ("water", "paint calm water with reflections", ["-c", "pscat"], 5),
    ("wash", "watercolour wash that bleeds at the edges", ["-c", "pscat"], 5),
    ("name", "pkwash", ["-c", "pscat"], 3),
    ("convert", "what should I call a method that converts a value", ["-c", "rust-api-guidelines"], 3),
    ("browser", "test a web page in a browser", [], 3),
    ("headstone", "an inscription for a headstone", ["-c", "pscat", "-n", "20"], 20),
    ("chisel", "chiseled stone lettering", ["-c", "pscat"], 3),
    ("specks", SPECKS, ["-c", "pscat"], 3),
    # The other wordings are those of p08 in eval/rephrased/tune.json.
    ("specks3", SPECKS, ["-c", "pscat", "-r", "stipple dot shading halftone",
                         "-r", "pointillism stippling density dots"], 3),
    ("sourdough", "How long should sourdough prove in a cold kitchen?", [], 3),
    ("old", "paint calm water with reflections", ["-c", "pscat", "--runtime", "pscat=0.5.0"], 3),
]

# id, ref, path, lines
READS = [
    ("wash", "pscat:skill/psart", "references/paint.md", "122-150"),
    ("convert", "rust-api-guidelines:naming", "naming.md", "49-57"),
]


def compact(value):
    return len(json.dumps(value, separators=(",", ":"), ensure_ascii=False).encode())


def cut(text, limit=SUMMARY_CHARS):
    text = " ".join(text.split())
    if len(text) <= limit:
        return text
    return text[:limit].rsplit(" ", 1)[0].rstrip(",;:") + "…"


def run(args, **kw):
    return subprocess.run(args, check=True, capture_output=True, text=True, **kw).stdout


def write(name, value):
    path = DATA / name
    path.write_text(json.dumps(value, indent=1, ensure_ascii=False) + "\n", encoding="utf8")
    print(f"{path.relative_to(ROOT)}: {path.stat().st_size} bytes")


def catalog(files):
    out = []
    for file in files:
        collection, resources, records, stored = None, [], 0, 0
        for line in open(file, encoding="utf8"):
            item = json.loads(line)
            if item["type"] == "collection":
                source = item.get("source", {})
                collection = {
                    "id": item["id"],
                    "title": item["title"],
                    "url": source.get("url"),
                    "revision": source.get("revision"),
                }
            elif item["type"] == "record":
                records += 1
            elif item["type"] == "content" and "text" in item:
                stored += item["bytes"]
            elif item["type"] == "resource":
                summary = cut(item["summary"])
                if not item.get("license"):
                    words = summary.split()
                    if len(words) > UNLICENSED_WORDS:
                        summary = " ".join(words[:UNLICENSED_WORDS]).rstrip(",.;:") + "…"
                resources.append({
                    "id": item["id"],
                    "kind": item["kind"],
                    "title": item["title"],
                    "summary": summary,
                    "license": item.get("license"),
                })
        resources.sort(key=lambda r: r["id"])
        out.append({**collection, "records": records, "stored_bytes": stored, "resources": resources})
    out.sort(key=lambda c: -len(c["resources"]))
    write("catalog.json", {"collections": out})


def answers(program, catalog_dir, model_dir):
    base = [program, "{}", "--dir", catalog_dir, "--model-dir", model_dir]

    def ask(command, *args):
        return json.loads(run([a.format(command) if a == "{}" else a for a in base] + list(args) + ["--json"]))

    searches = {}
    for key, query, extra, keep in QUERIES:
        answer = ask("search", query, *extra)
        searches[key] = {
            "query": query,
            "args": extra,
            "bytes": compact(answer),
            "incompatible": answer["incompatible"],
            "hits": [
                {
                    "ref": h["ref"],
                    "kind": h["kind"],
                    "title": h["title"],
                    "summary": cut(h["summary"], 150) if h.get("license") else
                    " ".join(h["summary"].split()[:UNLICENSED_WORDS]) + "…",
                    "needs": [f"{r['runtime']} {r['version']}" for r in h["compatibility"].get("requires", [])],
                    "match": h["matches"][0]["title"],
                    "path": (h["matches"][0].get("content") or {}).get("path"),
                    "lines": (h["matches"][0].get("content") or {}).get("lines"),
                    "via": h["matches"][0]["via"],
                }
                for h in answer["hits"][:keep]
            ],
        }
    reads = {}
    for key, ref, path, lines in READS:
        answer = ask("get", ref, path, "--lines", lines)
        reads[key] = {
            "ref": ref, "path": path, "lines": lines,
            "bytes": compact(answer), "total_lines": answer["total_lines"],
            "text": answer["text"],
        }
    described = ask("describe", "pscat:library/paintkit")
    paintkit = next(f for f in described["files"] if f["path"] == "lib/paintkit.ps")
    write("answers.json", {"searches": searches, "reads": reads,
                           "paintkit_ps_bytes": paintkit["bytes"]})


def walkthrough(program, pscat):
    """The steps of docs/packages.md, with this machine's paths taken out."""
    steps = []
    with tempfile.TemporaryDirectory() as tmp:
        tmp = pathlib.Path(tmp).resolve()
        hide = [(str(tmp / "work"), "/path/to"), (str(pathlib.Path(pscat).resolve()), "pscat"),
                (str(pscat), "pscat"), (str(ROOT) + "/", "")]
        (tmp / "work").mkdir()

        def step(key, *args, extra=()):
            real = [str(ROOT / a) if a.startswith("examples/") else a for a in args]
            done = subprocess.run([program, *real, *extra], cwd=tmp / "work", capture_output=True, text=True)
            out = done.stdout + done.stderr
            for old, new in hide:
                out = out.replace(old, new)
            steps.append({"id": key, "args": list(args), "exit": done.returncode, "out": out.rstrip("\n")})

        local = ("--pscat", str(pscat), "--cache", str(tmp / "cache"))
        step("pack", "pack", "examples/packages/water")
        step("publish-water", "publish", "examples/packages/water", "--registry", "registry")
        step("publish-lake", "publish", "examples/packages/lake", "--registry", "registry")
        step("install", "install", "demo/lake@^0.1", "--registry", "registry", "--env", "env", extra=local)
        step("verify", "verify", "--env", "env")
        step("list", "list", "--env", "env")
        (tmp / "work" / "packages.lock").write_bytes((tmp / "work" / "env" / "packages.lock").read_bytes())
        step("locked", "install", "--locked", "--lock", "packages.lock", "--env", "env2", "--offline", extra=local)
        step("missing", "install", "demo/lake@^2", "--registry", "registry", "--env", "env3", extra=local)
        with open(tmp / "work/env/lib/demo-water/water.ps", "a", encoding="utf8") as f:
            f.write("% edited\n")
        step("edited", "verify", "--env", "env")
        step("refused", "install", "demo/lake@^0.1", "--registry", "registry", "--env", "env", extra=local)
    write("walkthrough.json", {"steps": steps})


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--bin", required=True, help="folder with the built programs")
    p.add_argument("--catalog", required=True)
    p.add_argument("--model", required=True)
    p.add_argument("--pscat", required=True)
    p.add_argument("collections", nargs="+", help="the collection files in that catalog")
    a = p.parse_args()
    # The names of the programs, as in build.py.
    import build
    bin_dir = pathlib.Path(a.bin).resolve()
    DATA.mkdir(exist_ok=True)
    catalog(a.collections)
    answers(str(bin_dir / build.CMD), a.catalog, a.model)
    walkthrough(str(bin_dir / f"{build.CMD}-pkg-pscat"), pathlib.Path(a.pscat).resolve())


if __name__ == "__main__":
    main()
