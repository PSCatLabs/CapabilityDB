# Search quality, 2026-12-23

**In short.** Meaning and words together rank better (nDCG) than either alone, also on queries that were not used to choose the setting. Everyday tasks and exact names work well. Oblique paraphrases are weak: for PSCat, about half or more of the good answers are missing from the first five.

The labels come from one language model and nobody checked them ([README](README.md)). These numbers compare settings. They do not show how useful the tool is to people.

## Chosen setting

Words count half as much as meaning when ordering resources; exact names come first; the bge query prefix stays on. It was chosen on the tuning queries from word weights 0.25, 0.5, 1 and 2, with and without the prefix. The test queries were run after that.

## Test queries

| Collection | Mode | Queries | Recall@5 | MRR@10 | nDCG@10 | Evidence@5 |
|---|---|---|---|---|---|---|
| PSCat | words | 37 | 0.755 | 0.590 | 0.681 | 0.500 |
| | meaning | 37 | 0.764 | 0.650 | 0.721 | 0.618 |
| | **both** | 37 | **0.784** | **0.658** | **0.754** | **0.676** |
| Rust API Guidelines | words | 10 | 0.900 | 0.678 | 0.762 | 0.900 |
| | meaning | 10 | 0.950 | 0.800 | 0.869 | 1.000 |
| | **both** | 10 | **0.950** | **0.850** | **0.896** | **1.000** |

By nDCG against meaning alone, both together won 21 and lost 3 PSCat queries, and won 7 and lost 2 of the Rust ones.

PSCat by category, chosen setting:

| Category | Test: queries, Recall@5, nDCG@10 | Tune: queries, Recall@5, nDCG@10 |
|---|---|---|
| exact | 8, 1.00, 0.96 | 8, 1.00, 0.94 |
| task | 12, 0.86, 0.82 | 13, 0.91, 0.82 |
| ambiguous | 5, 0.85, 0.85 | 6, 0.96, 0.95 |
| version, with an answer | 3, 0.67, 0.59 | 3, 0.89, 0.90 |
| **paraphrase** | 9, **0.49**, 0.48 | 9, **0.30**, 0.39 |

## Tuning queries

| Mode | PSCat (39): Recall@5, MRR, nDCG | Rust (11): Recall@5, MRR, nDCG |
|---|---|---|
| words | 0.717, 0.555, 0.670 | 0.818, 0.734, 0.759 |
| meaning | 0.788, 0.660, 0.755 | 0.909, 0.827, 0.848 |
| both, words 0.25 | 0.800, 0.657, 0.756 | 0.909, 0.812, 0.846 |
| **both, words 0.5** | 0.791, 0.687, 0.772 | 0.909, 0.850, 0.865 |
| both, words 1 | 0.777, 0.690, 0.765 | 0.909, 0.800, 0.831 |
| both, words 2 | 0.730, 0.649, 0.745 | 0.818, 0.752, 0.794 |
| both, words 0.5, no prefix | 0.774, 0.695, 0.770 | 0.909, 0.848, 0.869 |

## What else was seen

- **The prefix hardly matters.** It is a little better on tuning and a little worse on the PSCat test queries (nDCG 0.754 with, 0.760 without). One query moves a PSCat mean by up to 0.03.
- **Version limits:** all four queries whose answers need a newer runtime passed.
- **Nothing says "no match".** All `none` queries got a full page of hits. "How long should sourdough prove in a cold kitchen?" returned `library/drychalk` first. An agent has to read the evidence.
- **Two collections searched together** barely changed PSCat (nDCG 0.751 on test) but cost the small Rust collection more: nDCG 0.896 to 0.782. Naming the collection helps.
- **Evidence counts both lists alike.** At half weight, passages found by words were hardly ever shown. This was changed after the test run; the order of results is the same. Evidence@5 went from 0.697 to 0.788 on tuning and from 0.706 to 0.676 on test, so the gain is not established.

## How it was run

- 142 resources and 1,098 records: PSCat 0.8.0 at `a684c21a` (127, 1,005) and the Rust API Guidelines (15, 93).
- bge-small-en-v1.5 at `5c38ec7c405e`, 384 dimensions, exact cosine.
- Apple M4, 16 GB, macOS, release build, with other builds running.
- Embedding: 34.8 s and 4.0 s. The catalog is 5.0 MB. Slowest search, including the model: 47 ms.

```sh
export CAPDB_MODEL_DIR=<model folder>
cargo run --release -p capdb-eval -- --catalog <empty folder> \
  --import pscat.jsonl --import rust-api-guidelines.jsonl \
  --split tune --words 0.25 --words 0.5 --words 1 --words 2 \
  eval/queries/pscat.jsonl eval/queries/rust-api-guidelines.jsonl
```

`--show` lists imperfect queries with what came back, and `--mixed` searches all collections. The test queries have now been seen: a later change that claims better quality needs new ones.
