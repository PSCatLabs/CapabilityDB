# Search quality, 2026-12-23

**In short.** Sending two other wordings with a request (`rephrased`) is the largest gain found: on 46 new queries it ranked 32 better and 4 worse. With one wording, exact names work well, plain tasks fairly well, and oblique paraphrases badly.

**A correction.** The first test found meaning and words together better than meaning alone. The new PSCat queries do not confirm that for one wording: nDCG is 0.600 together and 0.624 for meaning alone, and together won 12 queries and lost 10, so there is no clear difference. With three wordings, together is better (0.753 against 0.680; won 17, lost 7).

The labels come from one language model and nobody checked them ([README](README.md)). These numbers compare settings. They do not show how useful the tool is to people.

## New test queries: one wording against three

46 queries written and committed before any search over them, and before the setting was final, from the sources only (`queries/*-2.jsonl`). A second model (Claude Haiku) saw only the text of each query and one line about the collection, and wrote two other wordings (`rephrased/test-2.json`). Run once with the final setting.

| Collection | Wordings | Queries | Recall@5 | MRR@10 | nDCG@10 | Evidence@5 | nDCG won, lost |
|---|---|---|---|---|---|---|---|
| PSCat | 1 | 34 | 0.604 | 0.550 | 0.600 | 0.452 | |
| | **3** | 34 | **0.832** | **0.646** | **0.753** | **0.710** | 22, 4 |
| Rust API Guidelines | 1 | 12 | 0.833 | 0.710 | 0.788 | 0.750 | |
| | **3** | 12 | **1.000** | **0.896** | **0.920** | **1.000** | 10, 0 |

| PSCat, by category | Queries | Recall@5: 1, 3 | nDCG@10: 1, 3 |
|---|---|---|---|
| exact | 4 | 1.00, 1.00 | 1.00, 0.89 |
| task | 12 | 0.71, 0.88 | 0.68, 0.82 |
| ambiguous | 4 | 0.75, 0.80 | 0.88, 0.89 |
| **paraphrase** | 14 | **0.36, 0.76** | 0.34, 0.62 |

- These queries are harder than the first ones: with one wording, PSCat Recall@5 is 0.604 here and 0.784 there. Take the lower number as the honest one for a new user.
- An exact name should be sent alone. Guesses around it can only do harm, as `et-tonemap` shows, a procedure the importer does not list as a name.
- The queries and the other wordings both come from Claude models. Another agent may guess less well, or better.

## Will an agent use it?

Claude Code with Claude Haiku, only the three search tools, nothing said about searching. A first trial asked four questions once, then the instructions were changed, and four questions, two of them the same, were asked twice with each version:

| Server instructions | Sessions that searched | Of these, with `rephrased` |
|---|---|---|
| before this change, first trial | 2 of 4 | 2 |
| before this change, second trial | 1 of 8 | 0 |
| "search before you answer from memory" | 8 of 8 | 8 |

Codex 0.180.0, one question with the new instructions: it searched, with two other wordings, and answered correctly.

Searching is not yet a good answer: both times, the headstone question ended with an ordinary font and not the carved one that the collection has. A small trial. The instructions now ask the agent to search even if it thinks it knows the answer, so it will search more than before.

## Tried for paraphrases

On the tuning queries, in a separate Python copy of the ranking that gives nearly the same scores (nDCG 0.778 there, 0.772 here), PSCat, both lists, one wording unless stated:

| Change | nDCG@10 | Paraphrase Recall@5 | Cost |
|---|---|---|---|
| none (bge-small) | 0.778 | 0.35 | |
| title and summary in the embedded text | 0.782 | 0.29 | embed again |
| bge-base | 0.772 | 0.28 | model 438 MB, not 133 |
| arctic-embed-m-v1.5 | 0.766 | 0.30 | 436 MB |
| Qwen3-Embedding-0.6B | 0.766 | 0.21 | 1.2 GB, about 4 times slower than bge-base |
| reranker ms-marco-MiniLM-L6, fused | 0.789 | 0.23 | 91 MB more, and worse on Rust (0.779 from 0.853) |
| **two other wordings** | **0.850** | **0.66** | two more query embeddings |

No larger model helped enough to pay for its size. The agent that asks already has a large model: it can say "stipple" when the user says "specks".

**Weight.** Two other wordings at full weight had a slightly better mean in that copy (0.850 against 0.836 at half) but pushed right answers for plain tasks out: Recall@5 0.84, against 0.89 at half and 0.88 without. They count half, so that two guesses do not outvote the request. Lists are cut at 400 records and no longer at 100, which helps only when there are several wordings.

## Chosen setting

Words count half as much as meaning when ordering resources; exact names come first; the bge query prefix stays on. It was chosen on the tuning queries from word weights 0.25, 0.5, 1 and 2, with and without the prefix. The test queries were run after that. The tables from here on have one wording and lists of 100 records.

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
export NOSEWISE_MODEL_DIR=<model folder>
cargo run --release -p nosewise-eval -- --catalog <empty folder> \
  --import pscat.jsonl --import rust-api-guidelines.jsonl \
  --split tune --words 0.25 --words 0.5 --words 1 --words 2 \
  eval/queries/pscat.jsonl eval/queries/rust-api-guidelines.jsonl
```

`--show` lists imperfect queries with what came back, and `--mixed` searches all collections. `--rephrased eval/rephrased/test-2.json` adds the other wordings. All test queries have now been seen: a later change that claims better quality needs new ones.
