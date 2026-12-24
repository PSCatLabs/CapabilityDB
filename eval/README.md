# Evaluation queries

Queries with the resources that should answer them, used to choose ranking weights and to report quality (#11).

**Who labelled them.** One language model (Claude), from the PSCat 0.8.0 source, without running a search or seeing any result over this corpus. It had read the five-query model check in the [technology audit](../docs/audit/technology.md), section 4.3, which uses other text. No human checked the labels, and nobody labelled them a second time. This limits what they show:

- They can compare two rankings on the same corpus. They do not show how good the tool is for real users.
- The query writer had read the source, so queries may be closer to its wording and structure than a real agent's would be.
- Some right answers are surely unlabelled. They count as wrong, so scores are too low rather than too high.
- Each split has under 40 queries that count towards the means, so one query can move a mean by almost 0.03. Report the number of queries won and lost, not only the means.

`rust-api-guidelines` has 25 queries, labelled the same way: by one language model (Claude) from the files in `fixtures/rust-api-guidelines`, before any search over them. It also wrote the importer and had read the records it makes, so it knew how the text is split. The checklist names every guideline in a line, so it has grade 1 wherever a guideline is the answer.

The `-2` files (46 queries) were written later by another session of the same kind of model, from the sources, without a search or a look at the results. It had seen the first queries, so as not to repeat them.

## Files

| Path | What |
|---|---|
| `queries/<collection>.jsonl` | One query per line |
| `refs/<collection>.txt` | Every id a label may use, sorted |
| `queries/<collection>-2.jsonl` | Later queries for the same collection, all `test` |
| `rephrased/*.json` | Two other wordings for each query, by a model that saw only the query text |
| `check.py` | Checks the queries: `python3 -I eval/check.py` |

| Field | Meaning |
|---|---|
| `id` | Unique across all files |
| `category` | `task`, `paraphrase` (avoids the source's words), `exact`, `ambiguous`, `none` (no good answer) or `version` |
| `query` | Sent as it is |
| `runtimes`, `collections`, `kinds`, `tags` | Optional; copied into the search request |
| `relevant` | `[{ref, grade}]`, empty if nothing answers |
| `excluded` | Would answer, but the source says they need a newer runtime than `runtimes` |
| `evidence` | Record names, any of which should appear in the evidence for a grade 3 hit |
| `group` | Queries about the same thing; they stay in one split |
| `split` | `tune` or `test` |
| `note` | Where in the source the label comes from |

**Grades.** 3: does the job, or is a guide to exactly that job. 2: a broader guide that teaches it, a close alternative, or a worked example of the whole task. 1: covers part of it. A library that is only loaded by the answer is not relevant, nor is a page that only mentions the name. For an exact name, the resource that defines it is 3 and its guide and demo are 1.

**PSCat ids.** `library/<path under lib>`; `skill/<name>`; `example/<file stem>` for the 47 gallery pieces, the 22 `paintkit*_demo` files and the four `dry*_specimen` files; `builtin/<kind>` for catalog rows with no library. `refs/pscat.txt` was made from the source tree by these rules, not from an importer. The runtime is called `pscat`.

## Splits

Choose weights, the query prefix and anything else on `tune` only. Run `test` once, for the report. `check.py` assigns whole groups, largest first and then by SHA-256 of the group name, to whichever split keeps the categories even. The files are frozen once results have been seen: put new queries in a new file.

## Metrics

Send each query with `limit: 10` and no `token_budget`. The hits are the returned resources, in order. A ref that is not labelled has grade 0.

Over the queries with at least one relevant ref:

- **Recall@5**: labelled refs of grade 2 or 3 in the first 5 hits, divided by the smaller of 5 and the number of such refs.
- **MRR@10**: 1 / rank of the first grade 3 hit in the first 10, or 0 if there is none.
- **nDCG@10**: DCG = sum over ranks i = 1 to 10 of (2^grade - 1) / log2(i + 1), divided by the DCG of the labels sorted by grade and cut at 10.
- **Evidence@5** (secondary, queries with `evidence`): share where a grade 3 hit in the first 5 has a match whose title contains one of the names, as a whole word and ignoring case.

Report the mean over queries, for each category and overall, for each split, with the number of queries. First check every labelled ref against the catalog. If one is missing, list it and still count it as not found: that is an importer fault, not a reason to drop the label.

**Queries with no answer** (`none`) are left out of those means. A nearest neighbour always exists and the response has no way to say "nothing fits", so a hit here is not a ranking error. Report for them the number of queries and the first hit of each, for a reader to judge whether its evidence is misleading. If the tool ever gets a way to abstain, also report how often it does so here and, as the cost, on answerable queries.

**Version queries** with an empty `relevant` are also left out of the means. Report how many pass: no `excluded` ref is among the hits, and `incompatible` is at least 1. This tests the importer's `requires` as well as the search, because a resource with no stated requirement is shown. An importer that gave everything the same requirement would pass these without being right; no query yet asks for something that works on an old runtime.

`v03` was written after its author saw that `compatibility()` in `nosewise-core` calls `0.9.0-rc.1` incompatible with `>=0.7.1`. It guards that bug, which is fixed (#20). There is no 0.9.0-rc.1 release; the number stands for any later pre-release.

## Adding a collection

A second, unrelated collection shows whether the core is generic. Its importer's author, or someone else who has not seen results:

1. picks the collection id, and writes `refs/<id>.txt` from the source;
2. writes at least 15 queries in `queries/<id>.jsonl` from the source, in the same format, with every category that makes sense and at least two `none`;
3. fills `split` from `python3 -I eval/check.py --split`, and runs the check;
4. commits the queries before running any search over that collection, and says in this file who labelled them.

Report its numbers separately. Then search both collections together, unfiltered, and report how the means change: the other collection is noise.
