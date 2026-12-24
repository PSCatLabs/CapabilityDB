#!/usr/bin/env python3
"""Runs agents on the same tasks with and without nosewise. See README.md.

    python3 -I run.py export  --collection C.jsonl --work DIR
    python3 -I run.py run     --work DIR --out results.jsonl --model M ... (see --help)
    python3 -I run.py report  results.jsonl
"""
import argparse, collections, concurrent.futures, json, os, pathlib, random, re, shutil, statistics
import struct, subprocess, sys, tempfile, threading, time, zlib

HERE = pathlib.Path(__file__).resolve().parent
QUERIES = HERE.parent / "queries" / "pscat-2.jsonl"
SETUPS = ("memory", "files", "repo", "nosewise")
SEARCH_TOOLS = ["mcp__nosewise__search", "mcp__nosewise__describe", "mcp__nosewise__get_content"]
FILE_TOOLS = ["Read", "Grep", "Glob"]
# List prices in dollars for a million tokens, 2026-12-10: input, output.
PRICES = {"claude-haiku-5-5": (0.10, 0.50), "claude-sonnet-5-6": (2.0, 10.0), "claude-opus-5-6": (4.0, 20.0)}
# Requests that are not for a drawing or a font, so there is no page to check.
NOT_DRAWN = {"2t08", "2t10", "2t12", "2p08", "2p13", "2p14"}
SECONDS = 240
DOLLARS = 1.0

ACCESS = {
    "memory": "You cannot see its files. Answer from what you know.",
    "files": "Its libraries, guides and examples are the files in the current folder. Look there first.",
    "repo": "Its libraries, guides and examples are somewhere in its source code, in the current folder. Look there first.",
    "nosewise": "Its libraries, guides and examples are in the nosewise collection `pscat`. Look there first.",
}
FIND = """Which one library, guide or example should be used for this request, and which procedure, operator or \
font in it? Do not carry out the request. End your answer with one line of JSON: \
{"path": "<path of that file, or its ref>", "name": "<procedure, operator or font>"}"""
DO = """Write a complete PostScript program for PSCat 0.8.0 that does this on one page of 612 by 792 points. Use \
the library procedure or font that was made for it, rather than drawing it from scratch. A library is loaded by its \
path, for example `(lib/artkit.ps) run`. You cannot run the program. End your answer with the whole program in one \
```postscript block."""


def tasks(path=QUERIES):
    queries = [json.loads(line) for line in open(path, encoding="utf8")]
    queries = [q for q in queries if q["relevant"]]
    out = []
    for q in queries:
        out.append({**q, "job": "find"})
    for q in queries:
        if q["category"] in ("task", "paraphrase") and q["id"] not in NOT_DRAWN:
            out.append({**q, "job": "do"})
    return out


def prompt(task, setup):
    ask = FIND if task["job"] == "find" else DO
    return (f"PSCat is a PostScript interpreter with its own library of procedures, fonts, guides and examples. "
            f"{ACCESS[setup]}\n\nRequest: {task['query']}\n\n{ask}")


# ---------------------------------------------------------------- the same text as files

def file_of(resource, path):
    """Where a stored file goes; the ids say what the paths leave out."""
    kind, _, name = resource.partition("/")
    return f"skills/{name}/{path}" if kind == "skill" else path


def export(collection, out):
    """Writes the text of every stored file, and the records of resources that have no file."""
    out = pathlib.Path(out)
    rows = [json.loads(line) for line in open(collection, encoding="utf8")]
    where, loose = {}, collections.defaultdict(list)
    for r in rows:
        if r["type"] == "content" and r.get("text") is not None:
            path = file_of(r["resource"], r["path"])
            target = out / path
            assert out.resolve() in target.resolve().parents, path
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(r["text"], encoding="utf8")
            where[path] = r["resource"]
    stored = set(where.values())
    for r in rows:
        if r["type"] == "record" and r["resource"] not in stored:
            loose[r["resource"]].append(f"## {r['title']}\n\n{r['text']}\n")
    for resource, parts in loose.items():
        target = out / f"{resource}.md"
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text("\n".join(parts), encoding="utf8")
        where[f"{resource}.md"] = resource
    return where


# ---------------------------------------------------------------- grading

def resource_of(answer, where):
    """The resource an answer names, by ref or by path."""
    a = str(answer).strip().strip("`").split("#")[0].split(" ")[0]
    ids = set(where.values())
    if a.startswith("pscat:"):
        a = a[len("pscat:"):]
    for candidate in (a, a.removesuffix(".ps"), a.removesuffix(".md")):
        if candidate in ids:
            return candidate
    parts = a.strip("/").split("/")
    for i in range(len(parts)):  # an absolute path, or one with a folder in front
        tail = "/".join(parts[i:])
        if tail in where:
            return where[tail]
    if len(parts) >= 2 and parts[0] == "skill" and "/".join(parts[:2]) in ids:
        return "/".join(parts[:2])
    if len(parts) >= 2 and parts[-2] == "skills" and f"skill/{parts[-1]}" in ids:
        return f"skill/{parts[-1]}"
    # A path inside a skill without the skill's name in it, if only one skill has that file.
    found = {r for p, r in where.items() if p.endswith("/" + a)} if "/" in a else set()
    return found.pop() if len(found) == 1 else None


def grade_find(task, text, where):
    answer = None
    for m in re.finditer(r"\{[^{}]*\}", text or ""):
        try:
            d = json.loads(m.group())
        except ValueError:
            continue
        if isinstance(d, dict) and "path" in d:
            answer = d
    if answer is None:
        return {"right": False, "why": "no answer"}
    got = resource_of(answer["path"], where)
    grades = {r["ref"].removeprefix("pscat:"): r["grade"] for r in task["relevant"]}
    grade = grades.get(got, 0)
    names = [n.lower() for n in task.get("evidence") or []]
    said = re.findall(r"[^\s,;()`\"/]+", str(answer.get("name", "")).lower())
    return {"right": grade == 3, "grade": grade, "named": any(n in said for n in names) if names else None,
            "path": str(answer["path"])[-120:], "name": str(answer.get("name", ""))[:80], "resource": got}


def code_only(ps):
    """PostScript without comments and strings."""
    out, i, depth = [], 0, 0
    while i < len(ps):
        c = ps[i]
        if depth:
            if c == "\\":
                i += 1
            elif c == "(":
                depth += 1
            elif c == ")":
                depth -= 1
        elif c == "(":
            depth = 1
            out.append(" ")
        elif c == "%":
            while i < len(ps) and ps[i] not in "\r\n":
                i += 1
            out.append("\n")
        else:
            out.append(c)
        i += 1
    return "".join(out)


def colours(png):
    """The number of different pixels in a PNG, up to 3. An empty page has 1."""
    data, at, idat = pathlib.Path(png).read_bytes(), 8, b""
    while at < len(data):
        size, kind = struct.unpack(">I4s", data[at:at + 8])
        body = data[at + 8:at + 8 + size]
        if kind == b"IHDR":
            width, height, depth, colour = struct.unpack(">IIBB", body[:10])
        elif kind == b"IDAT":
            idat += body
        at += size + 12
    channels = {0: 1, 2: 3, 4: 2, 6: 4}[colour]
    assert depth == 8
    raw, stride, seen = zlib.decompress(idat), width * channels, set()
    before = bytearray(stride)
    for y in range(height):
        f, row = raw[y * (stride + 1)], bytearray(raw[y * (stride + 1) + 1:(y + 1) * (stride + 1)])
        for x in range(stride):
            a = row[x - channels] if x >= channels else 0
            b, c = before[x], before[x - channels] if x >= channels else 0
            if f == 1: row[x] = (row[x] + a) & 255
            elif f == 2: row[x] = (row[x] + b) & 255
            elif f == 3: row[x] = (row[x] + (a + b) // 2) & 255
            elif f == 4:
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                row[x] = (row[x] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 255
        seen.update(bytes(row[x:x + channels]) for x in range(0, stride, channels))
        if len(seen) > 2:
            return 3
        before = row
    return len(seen)


def error_line(stderr):
    """PostScript's error, or else the first line. A warning about a font can come before the error."""
    lines = stderr.strip().splitlines() or [""]
    return next((l for l in lines if l.startswith("%%[ Error")), lines[0])[:200]


def grade_do(task, text, pscat):
    """Runs the program in PSCat's sandbox: no writes, no network, reads only its own lib."""
    blocks = re.findall(r"```(?:postscript|ps)?[ \t]*\n(.*?)```", text or "", re.S | re.I)
    if not blocks:
        return {"right": False, "why": "no program"}
    program = blocks[-1]
    with tempfile.TemporaryDirectory() as tmp:
        tmp = pathlib.Path(tmp)
        (tmp / "a.ps").write_text(program, encoding="utf8")
        try:
            done = subprocess.run([pscat, "--page", "612x792", "--profile-json", "--profile-top", "0", "--png", "a.png", "a.ps"],
                                  cwd=tmp, capture_output=True, text=True, errors="replace", timeout=90, stdin=subprocess.DEVNULL)
        except subprocess.TimeoutExpired:
            return {"right": False, "why": "too slow", "program": program}
        runs = done.returncode == 0
        shot = tmp / "a.png"
        drawn = runs and shot.exists() and colours(shot) > 1
        called = set()
        for line in (done.stderr + "\n" + done.stdout).splitlines():
            if line.lstrip().startswith("{") and '"' in line:
                called |= set(re.findall(r'"name"\s*:\s*"([^"]+)"', line))
    code = code_only(program)
    names = task.get("evidence") or []
    # A procedure must really have been called. Fonts and dictionaries are not procedures: their name must be
    # a literal in the program.
    used = [n for n in names if n in called or re.search(rf"/{re.escape(n)}(?![\w-])", code)]
    defined = [n for n in used if re.search(rf"/{re.escape(n)}\s*\{{", code)]  # its own procedure of that name
    used = [n for n in used if n not in defined]
    why = "" if used and drawn else "error" if not runs else "empty page" if not drawn else "not the library's way"
    return {"right": bool(used and drawn), "runs": runs, "drawn": drawn, "used": used, "why": why,
            "error": "" if runs else error_line(done.stderr), "program": program}


# ---------------------------------------------------------------- one agent run

def one(job, args, where):
    task, setup, rep = job
    own = {"memory": [], "files": FILE_TOOLS, "repo": FILE_TOOLS, "nosewise": SEARCH_TOOLS}[setup]
    command = ["claude", "-p", prompt(task, setup), "--model", args.model, "--effort", args.effort,
               "--restricted", "--setting-sources", "", "--strict-mcp-config", "--disable-slash-commands",
               "--no-session-persistence", "--output-format", "stream-json", "--verbose",
               "--max-budget-usd", str(DOLLARS), "--tools", ",".join(FILE_TOOLS) if setup in ("files", "repo") else ""]
    if own:
        command += ["--allowedTools", ",".join(own)]
    if setup == "nosewise":
        server = {"command": args.nosewise, "args": ["--dir", args.catalog, "--model-dir", args.model_dir, "serve"]}
        command += ["--mcp-config", json.dumps({"mcpServers": {"nosewise": server}})]
    row = {"model": args.model, "effort": args.effort, "setup": setup, "job": task["job"], "task": task["id"],
           "category": task["category"], "rep": rep}
    start = time.time()
    with tempfile.TemporaryDirectory(prefix="ab-") as empty:
        cwd = {"files": pathlib.Path(args.work) / "files", "repo": args.repo}.get(setup, empty)
        try:
            done = subprocess.run(command, cwd=cwd, capture_output=True, text=True, timeout=SECONDS, stdin=subprocess.DEVNULL)
            out, cut = done.stdout, None
        except subprocess.TimeoutExpired as e:
            out, cut = (e.stdout or b"").decode("utf8", "replace"), "time"
    events = []
    for line in out.splitlines():
        try:
            events.append(json.loads(line))
        except ValueError:
            pass
    init = next((e for e in events if e.get("subtype") == "init"), {})
    result = next((e for e in events if e["type"] == "result"), {})
    # Not what this setup should have: the run does not count, and is made again.
    servers = [(s["name"], s["status"]) for s in init.get("mcp_servers", [])]
    fault = None
    if sorted(init.get("tools", [])) != sorted(own):
        fault = f"tools: {init.get('tools')}"
    elif servers != ([("nosewise", "connected")] if setup == "nosewise" else []):
        fault = f"servers: {servers}"
    elif init.get("memory_paths") or init.get("skills"):
        fault = "memory or skills"
    elif result.get("api_error_status") or (not result and not cut):
        fault = f"api: {result.get('api_error_status')}"
    if fault:
        return {**row, "fault": fault}, events
    calls, given, seen = collections.Counter(), 0, {}
    for e in events:
        if e["type"] not in ("assistant", "user"):
            continue
        content = e["message"]["content"]
        if e["type"] == "assistant":
            seen[e["message"]["id"]] = e["message"]["usage"]
        for block in content if isinstance(content, list) else []:
            if block["type"] == "tool_use":
                calls[block["name"].split("__")[-1]] += 1
            elif block["type"] == "tool_result":
                given += len(json.dumps(block.get("content"), ensure_ascii=False).encode())
    if result.get("modelUsage"):
        models = result["modelUsage"].values()
        read = sum(m["cacheReadInputTokens"] for m in models)
        wrote = sum(m["cacheCreationInputTokens"] for m in models)
        fresh = sum(m["inputTokens"] for m in models)
        output = sum(m["outputTokens"] for m in models)
        cost = result["total_cost_usd"]
    else:  # stopped by the time limit: what was spent until then, without the unfinished request
        read = sum(u.get("cache_read_input_tokens", 0) for u in seen.values())
        wrote = sum(u.get("cache_creation_input_tokens", 0) for u in seen.values())
        fresh = sum(u.get("input_tokens", 0) for u in seen.values())
        output, cost = sum(u.get("output_tokens", 0) for u in seen.values()), None
    if not cut and result.get("subtype") != "success":
        cut = result.get("subtype")
    text = result.get("result") if not cut else None
    price = PRICES[args.model]
    row |= {"cut": cut, "seconds": round(time.time() - start, 1), "turns": result.get("num_turns"),
            "calls": dict(calls), "result_bytes": given, "input": read + wrote + fresh, "new_input": wrote + fresh,
            "output": output, "cost": cost,
            "cost_uncached": ((read + wrote + fresh) * price[0] + output * price[1]) / 1e6}
    grade = grade_find(task, text, where) if task["job"] == "find" else grade_do(task, text, args.pscat)
    if cut:
        grade = {"right": False, "why": f"limit: {cut}"}
    return {**row, **grade}, events


def run(args):
    work = pathlib.Path(args.work)
    where = json.loads((work / "where.json").read_text())
    logs = work / "logs" / args.model
    logs.mkdir(parents=True, exist_ok=True)
    out = pathlib.Path(args.out)
    done = set()
    if out.exists():
        for line in open(out, encoding="utf8"):
            r = json.loads(line)
            done.add((r["model"], r["effort"], r["setup"], r["job"], r["task"], r["rep"]))
    jobs = [(t, s, rep) for rep in range(args.reps) for t in tasks(args.queries) for s in args.setups
            if (not args.only or t["id"] in args.only) and t["job"] in args.jobs
            and (args.model, args.effort, s, t["job"], t["id"], rep) not in done]
    random.Random(52).shuffle(jobs)  # so no setup profits from the hour, the load or a warm cache
    lock, spent, stop = threading.Lock(), [0.0], time.time() + args.minutes * 60

    def work_on(job):
        if time.time() > stop or spent[0] > args.dollars:
            return "left"
        for _ in range(3):
            row, events = one(job, args, where)
            if "fault" not in row:
                break
            time.sleep(5)
        name = f"{row['setup']}-{row['job']}-{row['task']}-{row['rep']}"
        (logs / f"{name}.jsonl").write_text("\n".join(json.dumps(e) for e in events), encoding="utf8")
        with lock:
            if "fault" in row:
                print("FAULT", name, row["fault"], file=sys.stderr)
                return "fault"
            row.pop("program", None)
            spent[0] += row["cost"] or 0
            with open(out, "a", encoding="utf8") as f:
                f.write(json.dumps(row, ensure_ascii=False) + "\n")
        return "ok"

    with concurrent.futures.ThreadPoolExecutor(args.parallel) as pool:
        ends = collections.Counter(pool.map(work_on, jobs))
    print(f"{args.model}: {dict(ends)}, ${spent[0]:.3f}")


# ---------------------------------------------------------------- report

def report(paths):
    rows = [json.loads(line) for p in paths for line in open(p, encoding="utf8")]
    groups = collections.defaultdict(list)
    for r in rows:
        groups[r["job"], r["model"], r["setup"]].append(r)
    order = lambda k: (k[0] != "find", list(PRICES).index(k[1]), SETUPS.index(k[2]))
    print("| Job | Model | Setup | Runs | Right | Tokens in, median | Out, median | Turns, median | Cost a run | Cost a right answer | Over a limit |")
    print("|---|---|---|---|---|---|---|---|---|---|---|")
    mean = {}
    for key in sorted(groups, key=order):
        g = groups[key]
        by = collections.defaultdict(list)
        for r in g:
            by[r["task"]].append(r["right"])
        mean[key] = {t: statistics.mean(v) for t, v in by.items()}
        right, cost = sum(r["right"] for r in g), sum(r["cost"] or r["cost_uncached"] for r in g)
        turns = [r["turns"] for r in g if r["turns"]]
        print(f"| {key[0]} | {key[1]} | {key[2]} | {len(g)} | {right} ({right / len(g):.0%}) | "
              f"{statistics.median(r['input'] for r in g):,.0f} | {statistics.median(r['output'] for r in g):,.0f} | "
              f"{statistics.median(turns) if turns else 0:.0f} | ${cost / len(g):.4f} | "
              f"{f'${cost / right:.4f}' if right else 'none right'} | {sum(bool(r['cut']) for r in g)} |")

    def compare(a, b):
        """Difference in the share of right answers, a minus b, by task; 95 % interval from resampling tasks."""
        shared = sorted(set(mean[a]) & set(mean[b]))
        d = [mean[a][t] - mean[b][t] for t in shared]
        rng = random.Random(1)
        draws = sorted(statistics.mean(rng.choices(d, k=len(d))) for _ in range(10_000))
        return (f"{statistics.mean(d):+.0%} (95 %: {draws[250]:+.0%} to {draws[9749]:+.0%}); "
                f"better on {sum(x > 0 for x in d)} tasks, worse on {sum(x < 0 for x in d)}, same on {sum(x == 0 for x in d)}")

    print()
    for job in ("find", "do"):
        for m in PRICES:
            for other in ("files", "repo"):
                a, b = (job, m, "nosewise"), (job, m, other)
                if a in mean and b in mean:
                    print(f"- {job}, {m}, nosewise against {other}: {compare(a, b)}")
        for big in list(PRICES)[1:]:
            a, b = (job, "claude-haiku-5-5", "nosewise"), (job, big, "files")
            if a in mean and b in mean:
                print(f"- {job}, claude-haiku-5-5 with nosewise against {big} with files: {compare(a, b)}")
        for m, other in ((m, o) for m in PRICES for o in ("files", "repo")):
            a, b = (job, m, "nosewise"), (job, m, other)
            if a in mean and b in mean:
                never = lambda k: {t for t, v in mean[k].items() if v == 0}
                print(f"- {job}, {m}: never right with {other} but right at least once with nosewise: "
                      f"{sorted(never(b) - never(a))}; the reverse: {sorted(never(a) - never(b))}")


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(dest="command", required=True)
    e = sub.add_parser("export")
    e.add_argument("--collection", required=True)
    e.add_argument("--work", required=True)
    r = sub.add_parser("run")
    for name in ("work", "out", "model", "nosewise", "catalog", "model-dir", "pscat", "repo"):
        r.add_argument(f"--{name}", required=True)
    r.add_argument("--effort", default="medium")
    r.add_argument("--reps", type=int, default=3)
    r.add_argument("--parallel", type=int, default=4)
    r.add_argument("--dollars", type=float, default=5.0, help="start no more runs after this much")
    r.add_argument("--minutes", type=float, default=60, help="start no more runs after this long")
    r.add_argument("--setups", nargs="+", default=list(SETUPS), choices=SETUPS)
    r.add_argument("--jobs", nargs="+", default=["find", "do"], choices=["find", "do"])
    r.add_argument("--queries", default=str(QUERIES), help="other queries, for a trial")
    r.add_argument("--only", nargs="+", help="task ids")
    t = sub.add_parser("report")
    t.add_argument("results", nargs="+")
    a = p.parse_args()
    if a.command == "export":
        work = pathlib.Path(a.work)
        where = export(a.collection, work / "files")
        (work / "where.json").write_text(json.dumps(where, indent=1))
        print(f"{len(where)} files, {len(set(where.values()))} resources")
    elif a.command == "run":
        for name in ("work", "out", "nosewise", "catalog", "model_dir", "pscat", "repo"):
            setattr(a, name, str(pathlib.Path(getattr(a, name)).resolve()))
        run(a)
    else:
        report(a.results)


if __name__ == "__main__":
    main()
