#!/usr/bin/env python3
"""Draws the pictures and films of the site from the programs in this folder.

    python3 -I site/explain/draw.py --pscat PSCAT --psanim PSANIM [NAME ...]

Needs the released pscat 0.8.0 and psanim 0.3.0, and ffmpeg for the films.
CI does not run it: the results are in site/explain/out.
"""

import argparse
import pathlib
import re
import subprocess
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
OUT = HERE / "out"  # the programs run in this folder and read look.ps from it
VERSIONS = {"pscat": "pscat 0.8.0", "psanim": "psanim 0.3.0"}
STILLS = ["system", "ranks", "swap", "crates"]
FILMS = {"what": 26.0, "search": 47.5, "index": 44.0}  # the moment of the still before it plays


def run(*args, **kw):
    done = subprocess.run([str(a) for a in args], capture_output=True, text=True, cwd=HERE, **kw)
    if done.returncode:
        raise SystemExit(f"{' '.join(str(a) for a in args)}\n{done.stdout}{done.stderr}")
    return done.stdout


def still(pscat, name):
    program = (HERE / f"{name}.ps").read_text(encoding="utf8")
    sizes = dict((k, f"{w}x{h}") for k, w, h in re.findall(r"(wide|narrow) (\d+) (\d+)", program.split("\n")[0]))
    kit = (HERE / "kit.ps").read_text(encoding="utf8")
    for layout, page in sizes.items():
        for mode in ("light", "dark"):
            flags = f"/Dark {str(mode == 'dark').lower()} def /Narrow {str(layout == 'narrow').lower()} def\n"
            run(pscat, "--page", page, "--transparent", "--svg", OUT / f"{name}-{layout}-{mode}.svg", "-",
                input=flags + kit + program + "\nshowpage\n", timeout=60)
            f = OUT / f"{name}-{layout}-{mode}.svg"  # tenths are enough, and a third smaller
            f.write_text(re.sub(r"(\d+\.\d)\d+", r"\1", f.read_text(encoding="utf8")), encoding="utf8")


def film(psanim, name, poster):
    run(psanim, "check", HERE / f"{name}.ps")
    with tempfile.TemporaryDirectory() as tmp:
        raw, png = pathlib.Path(tmp) / "a.mp4", pathlib.Path(tmp) / "a.png"
        run(psanim, "render", HERE / f"{name}.ps", "--crf", "26", "-o", raw, "--poster", png, "--poster-at", poster)
        # No metadata, and the index first, so that a player can start before the end has loaded.
        run("ffmpeg", "-y", "-loglevel", "error", "-i", raw, "-c", "copy", "-map_metadata", "-1",
            "-movflags", "+faststart", OUT / f"{name}.mp4")
        run("ffmpeg", "-y", "-loglevel", "error", "-i", png, "-map_metadata", "-1", "-q:v", "4", OUT / f"{name}.jpg")


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--pscat", required=True)
    p.add_argument("--psanim", required=True)
    p.add_argument("names", nargs="*", default=[*STILLS, *FILMS])
    a = p.parse_args()
    for tool, want in VERSIONS.items():
        if (have := run(getattr(a, tool), "--version").strip()) != want:
            raise SystemExit(f"{have}, but the pictures were made with {want}")
    OUT.mkdir(exist_ok=True)
    for name in a.names:
        still(a.pscat, name) if name in STILLS else film(a.psanim, name, FILMS[name])
        print("drew", name)


if __name__ == "__main__":
    main()
