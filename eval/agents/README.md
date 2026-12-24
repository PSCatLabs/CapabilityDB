# Agents with and without search

Does an agent do better, or cheaper, with nosewise than with the same text as files? Issue #52. The rules below were committed before the first scored run.

## Setups

| Setup | The agent has | Shows |
|---|---|---|
| `memory` | no tools | what the model knows without PSCat's text |
| `files` | Read, Grep, Glob over the files of the collection: 137 files and two lists of built-in names, 3 MB, with telling names | the usual way at its best |
| `repo` | the same tools over PSCat's whole 0.8.0 source, about 2,700 files | the usual way in a real checkout |
| `nosewise` | only `search`, `describe` and `get_content` | this tool |

`files` and `nosewise` hold the same text. `repo` holds more, so it compares two real situations, not two ways to read one text. Every run is a new Claude Code session at medium effort, with the same request, no user settings, no other servers, skills or memory, and no way to run a program. The prompts differ in one sentence that says where to look.

## Tasks

All 34 queries of [`pscat-2.jsonl`](../queries/pscat-2.jsonl), which were labelled from the source before any search over them. None was left out.

- **Find:** name the one resource and procedure for a request. Right if the resource has grade 3. The report also keeps lower grades and whether the procedure is one of the `evidence` names.
- **Do:** write a program for the 20 `task` and `paraphrase` queries that ask for a drawing or a font. PSCat 0.8.0 runs it in its sandbox. Right if it ends without an error, the page is not empty, and it called a procedure from `evidence`, or names such a font or dictionary. PSCat's own call count says what was called, so a comment, or a procedure of the same name defined by the agent, does not count. Nobody judges how good the picture looks.

The six that are left out of *do*: 2t08 is a question about the server, 2t10 a check, 2t12 about another program, 2p08 has no procedure, 2p13 and 2p14 are not drawings.

## Measures

- Right answers, and the difference between two setups for each task, with a 95 % interval from resampling tasks.
- Tokens: all input tokens of all requests, cached or not, and output tokens.
- Cost as Claude Code reports it, at list prices. The runs used a subscription, so nobody paid these sums.
- Cost of a right answer: the cost of all runs divided by the number of right ones.
- **"Does not work"**: wrong or over a limit in every repeat.
- Limits: 240 seconds and $1 a run. Over a limit counts as wrong.

A run counts only if its log shows exactly the intended tools and, for `nosewise`, a connected server. Otherwise it is made again, up to three times. The order of runs is shuffled.

## Plan

Haiku 5.5: every setup, three repeats. Sonnet 5.6: `memory`, `files` and `nosewise`, one repeat. Opus 5.6 and more repeats wait for the owner, because of the cost.

## What we expected

A trial with seven of the *tuning* queries, one run each, came first. With files, Haiku and Sonnet found all seven. With nosewise they found all six that ran. Haiku used about a third of the tokens with nosewise; Sonnet's cost was about the same. So we expected little or no gain in right answers over `files`, and fewer tokens mostly for Haiku. The trial changed no rule except that it led to the `repo` setup.

## Limits of this test

- One library, one maker of labels (a language model), one agent program, one maker of models.
- Labels are incomplete, so a good answer can count as wrong, in every setup.
- The author of the tool made the test.
- PSCat's files have telling names and long comments. That helps Grep.

## Run it

`export` writes the files, `run` makes the runs and continues where it stopped, `report` prints the tables. Each needs only Python, `claude` and the programs named in `--help`.
