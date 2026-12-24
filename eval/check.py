#!/usr/bin/env python3
"""Checks the evaluation queries. Standard library only.

    python3 -I eval/check.py           check every eval/queries/*.jsonl
    python3 -I eval/check.py --split   print the split each query should have
"""

import collections
import hashlib
import json
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent
CATEGORIES = ["task", "paraphrase", "exact", "ambiguous", "none", "version"]
SPLITS = ["tune", "test"]
REQUIRED = {"id", "category", "query", "relevant", "note", "split"}
# Optional fields that go into the search request unchanged.
REQUEST = {"collections", "kinds", "tags", "runtimes"}
OPTIONAL = REQUEST | {"evidence", "excluded", "group"}
MINIMUM = {"pscat": 50}
MINIMUM_OTHER = 15
LATER = re.compile(r"-\d+$")
MAX_QUERY_CHARS = 1000  # MAX_QUERY_CHARS in nosewise-core/src/search.rs
SEMVER = re.compile(r"\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?")


def unique_keys(pairs):
    keys = [k for k, _ in pairs]
    if len(keys) != len(set(keys)):
        raise ValueError(f"repeated key in {keys}")
    return dict(pairs)


def assign(queries):
    """Whole groups, largest first, to the split that keeps categories even."""
    groups = collections.defaultdict(list)
    for q in queries:
        groups[q.get("group", q["id"])].append(q)

    def order(name):
        return (-len(groups[name]), hashlib.sha256(name.encode()).hexdigest())

    counts = {s: collections.Counter() for s in SPLITS}
    result = {}
    for name in sorted(groups, key=order):
        added = collections.Counter(q["category"] for q in groups[name])

        def imbalance(split):
            other = SPLITS[1 - SPLITS.index(split)]
            return sum(
                (counts[split][c] + added[c] - counts[other][c]) ** 2 for c in CATEGORIES
            )

        best = min(SPLITS, key=imbalance)  # a tie goes to "tune"
        counts[best] += added
        for q in groups[name]:
            result[q["id"]] = best
    return result


def strings(value):
    return isinstance(value, list) and all(isinstance(v, str) and v for v in value)


def check_query(q, refs):
    missing, unknown = REQUIRED - q.keys(), q.keys() - REQUIRED - OPTIONAL
    if missing or unknown:
        return [f"missing {sorted(missing)}, unknown {sorted(unknown)}"]
    out = []
    for field in ("id", "query", "note"):
        if not isinstance(q[field], str) or not q[field].strip():
            out.append(f"{field} is empty")
    if len(q["query"]) > MAX_QUERY_CHARS:
        out.append("query is too long")
    if q["category"] not in CATEGORIES:
        out.append(f"unknown category {q['category']!r}")
    if q["split"] not in SPLITS:
        out.append(f"unknown split {q['split']!r}")
    for field in ("collections", "kinds", "tags", "evidence", "excluded"):
        if field in q and not (strings(q[field]) and q[field]):
            out.append(f"{field} must be a list of strings, not empty")
    runtimes = q.get("runtimes", {})
    if not isinstance(runtimes, dict) or not all(
        isinstance(v, str) and SEMVER.fullmatch(v) for v in runtimes.values()
    ):
        out.append("runtimes must map names to full versions")
    relevant = []
    for item in q["relevant"]:
        if set(item) != {"ref", "grade"} or item["grade"] not in (1, 2, 3):
            out.append(f"bad label {item}")
        else:
            relevant.append(item["ref"])
    excluded = q.get("excluded", [])
    for ref in relevant + excluded:
        if ref not in refs:
            out.append(f"{ref} is not in the list of ids")
    if len(set(relevant + excluded)) != len(relevant + excluded):
        out.append("a ref is listed twice")
    if relevant and max(i["grade"] for i in q["relevant"]) != 3:
        out.append("an answerable query needs a grade 3")
    if q["category"] == "none" and (relevant or excluded):
        out.append("a 'none' query has no relevant or excluded refs")
    if not relevant and q["category"] != "none" and not excluded:
        out.append("no answer, so it must be 'none' or name what is excluded")
    if excluded and not runtimes:
        out.append("excluded needs runtimes")
    if q.get("evidence") and not relevant:
        out.append("evidence without an answer")
    return out


def check_file(path, seen):
    errors, queries = [], []
    # `pscat-2.jsonl` has later queries for the collection `pscat`, all for testing.
    collection = LATER.sub("", path.stem)
    refs_path = ROOT / "refs" / f"{collection}.txt"
    if not refs_path.is_file():
        return [f"{path.name}: no eval/refs/{collection}.txt"], []
    lines = refs_path.read_text("utf-8").split("\n")[:-1]
    refs = set(lines)
    if lines != sorted(refs):
        errors.append(f"{refs_path.name}: ids must be sorted and unique")
    if any(not r.startswith(f"{collection}:") for r in refs):
        errors.append(f"{refs_path.name}: ids must start with {collection}:")
    for number, line in enumerate(path.read_text("utf-8").splitlines(), 1):
        try:
            q = json.loads(line, object_pairs_hook=unique_keys)
        except ValueError as e:
            errors.append(f"{path.name}:{number}: {e}")
            continue
        found = check_query(q, refs)
        if not found:
            queries.append(q)
            for key in (q["id"], " ".join(q["query"].lower().split()) + str(q.get("runtimes"))):
                if key in seen:
                    found.append(f"repeats {seen[key]}")
                seen[key] = f"{path.name}:{number}"
        errors += [f"{path.name}:{number}: {e}" for e in found]
    if errors:
        return errors, queries
    if collection != path.stem:
        wrong = [q["id"] for q in queries if q["split"] != "test"]
        if wrong:
            errors.append(f"{path.name}: later queries are for testing only: {wrong}")
        return errors, queries
    expected = assign(queries)
    for q in queries:
        if q["split"] != expected[q["id"]]:
            errors.append(f"{path.name}: {q['id']} should be in {expected[q['id']]}")
    if len(queries) < MINIMUM.get(path.stem, MINIMUM_OTHER):
        errors.append(f"{path.name}: only {len(queries)} queries")
    for c in CATEGORIES:
        n = collections.Counter(q["split"] for q in queries if q["category"] == c)
        if abs(n["tune"] - n["test"]) > 2:
            errors.append(f"{path.name}: {c} is not balanced: {dict(n)}")
    return errors, queries


def main():
    paths = sorted((ROOT / "queries").glob("*.jsonl"))
    if "--split" in sys.argv:
        for path in paths:
            if LATER.search(path.stem):
                continue
            rows = [json.loads(x) for x in path.read_text("utf-8").splitlines()]
            for name, split in assign(rows).items():
                print(name, split)
        return 0
    failed, seen = not paths, {}
    for path in paths:
        errors, queries = check_file(path, seen)
        failed = failed or bool(errors)
        for e in errors:
            print(e, file=sys.stderr)
        print(f"{path.name}: {len(queries)} queries")
        for c in CATEGORIES:
            n = collections.Counter(q["split"] for q in queries if q["category"] == c)
            print(f"  {c:<11}{sum(n.values()):>3}  tune {n['tune']:>2}  test {n['test']:>2}")
    return int(failed)


if __name__ == "__main__":
    sys.exit(main())
