# Results: PSCat, 139 files

810 runs on 2026-12-24, macOS on an Apple M4, Claude Code at medium effort, nosewise at `3e4d2be`, PSCat 0.8.0. The rules are in the [README](README.md) and were committed before. Every run is in `results-pscat.jsonl`; `python3 run.py report results-pscat.jsonl` prints this:

| Job | Model | Setup | Runs | Right | Tokens in, median | Out, median | Turns, median | Cost a run | Cost a right answer | Over a limit |
|---|---|---|---|---|---|---|---|---|---|---|
| find | claude-haiku-5-5 | memory | 102 | 0 (0%) | 3,228 | 604 | 1 | $0.0005 | none right | 0 |
| find | claude-haiku-5-5 | files | 102 | 97 (95%) | 42,010 | 1,258 | 5 | $0.0031 | $0.0033 | 0 |
| find | claude-haiku-5-5 | repo | 102 | 88 (86%) | 53,098 | 1,624 | 6 | $0.0041 | $0.0047 | 0 |
| find | claude-haiku-5-5 | nosewise | 102 | 97 (95%) | 15,320 | 730 | 2 | $0.0020 | $0.0021 | 0 |
| find | claude-sonnet-5-6 | memory | 34 | 1 (3%) | 3,032 | 368 | 1 | $0.0070 | $0.2395 | 0 |
| find | claude-sonnet-5-6 | files | 34 | 33 (97%) | 25,716 | 592 | 4 | $0.0393 | $0.0405 | 0 |
| find | claude-sonnet-5-6 | nosewise | 34 | 34 (100%) | 27,028 | 586 | 3 | $0.0462 | $0.0462 | 0 |
| do | claude-haiku-5-5 | memory | 60 | 0 (0%) | 3,264 | 4,060 | 1 | $0.0026 | none right | 0 |
| do | claude-haiku-5-5 | files | 60 | 55 (92%) | 118,532 | 5,686 | 9 | $0.0100 | $0.0109 | 0 |
| do | claude-haiku-5-5 | repo | 60 | 53 (88%) | 131,211 | 6,915 | 10 | $0.0110 | $0.0124 | 0 |
| do | claude-haiku-5-5 | nosewise | 60 | 53 (88%) | 55,866 | 3,760 | 6 | $0.0062 | $0.0071 | 0 |
| do | claude-sonnet-5-6 | memory | 20 | 0 (0%) | 3,066 | 2,234 | 1 | $0.0292 | none right | 0 |
| do | claude-sonnet-5-6 | files | 20 | 16 (80%) | 51,840 | 2,948 | 5 | $0.1048 | $0.1309 | 0 |
| do | claude-sonnet-5-6 | nosewise | 20 | 18 (90%) | 48,913 | 2,928 | 4 | $0.1236 | $0.1373 | 0 |

- find, claude-haiku-5-5, nosewise against files: +0% (95 %: -3% to +3%); better on 1 tasks, worse on 1, same on 32
- find, claude-haiku-5-5, nosewise against repo: +9% (95 %: -2% to +21%); better on 7 tasks, worse on 2, same on 25
- find, claude-sonnet-5-6, nosewise against files: +3% (95 %: +0% to +9%); better on 1 tasks, worse on 0, same on 33
- find, claude-haiku-5-5 with nosewise against claude-sonnet-5-6 with files: -2% (95 %: -11% to +7%); better on 1 tasks, worse on 2, same on 31
- find, claude-haiku-5-5: never right with files but right at least once with nosewise: []; the reverse: ['2p09']
- find, claude-haiku-5-5: never right with repo but right at least once with nosewise: ['2p13', '2p14', '2t08']; the reverse: ['2p09']
- find, claude-sonnet-5-6: never right with files but right at least once with nosewise: ['2p13']; the reverse: []
- do, claude-haiku-5-5, nosewise against files: -3% (95 %: -15% to +8%); better on 2 tasks, worse on 4, same on 14
- do, claude-haiku-5-5, nosewise against repo: +0% (95 %: -7% to +7%); better on 2 tasks, worse on 2, same on 16
- do, claude-sonnet-5-6, nosewise against files: +10% (95 %: +0% to +25%); better on 2 tasks, worse on 0, same on 18
- do, claude-haiku-5-5 with nosewise against claude-sonnet-5-6 with files: +8% (95 %: -7% to +27%); better on 3 tasks, worse on 2, same on 15
- do, claude-haiku-5-5: never right with files but right at least once with nosewise: []; the reverse: ['2t09']
- do, claude-haiku-5-5: never right with repo but right at least once with nosewise: []; the reverse: []
- do, claude-sonnet-5-6: never right with files but right at least once with nosewise: ['2p09', '2t06']; the reverse: []

## What it shows

- **No gain in right answers.** With the same text, nosewise and Grep are level for both models: every difference is within chance.
- **Haiku is cheaper with nosewise:** 64 % fewer input tokens for *find* and 53 % fewer for *do*, and about 35 % less cost for each right answer.
- **Sonnet is not cheaper:** 14 % more cost for each right answer for *find*, 5 % more for *do*. Large search answers are one reason (#53).
- **Haiku with nosewise did about as well as Sonnet with files,** at about a twentieth of the cost. Most of that is the price of the model: Haiku with files did as well too.
- **The library's text matters most.** Without it, one of 216 runs was right.
- **Nothing was possible only with search.** The tables list tasks that only nosewise solved. Read by hand, none of them holds up; see below.

## Corrections after reading the misses

The tables follow the rules as committed. These points came later:

- **`repo` for *find* is graded too strictly.** In 11 of its 14 misses the agent named the right procedure or tool, but gave a guide of the repository that is not in the collection, so it could not match a label. Counted as right, `repo` has 99 of 102 (97 %) and not 88. The three tasks "never right with repo" (2p13, 2p14, 2t08) are this fault.
- **2p13:** Sonnet with files missed `hitregion` in its one run. Haiku with files found it in all three.
- **2p09** describes a fault, and the label is the procedure that prevents it. Drawing the fault, as Sonnet with files did, is a fair reading.
- **2t06:** Sonnet with files wrote a program with an error, in one run.
- **2p04** has a second good answer in paintkit that the label does not accept. It cost both setups a right answer.
- **2t09 and 2t11:** programs asked for fonts of a pack that was not installed. With Haiku that is 4 of the 7 misses of nosewise in *do*, and 2 of the 5 of files. The `error` field of these runs shows the warning about the font and not the error after it; `run.py` now keeps the error.

## Limits

34 and 20 tasks are too few to show differences under about ten points. The library is small and its files are well named. #54 repeats the test on thousands of skills, with a stronger baseline and open models.
