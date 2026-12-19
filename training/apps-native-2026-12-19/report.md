# App actions (D55): native run, Granite and Inkling, 2026-12-19

The 60 cases of `training/tests/v2/` (browser, office suite, desktop tools), native run (D54), greedy, 512-token limit, llama.cpp b13171, same harness as the model search.

| Model | File | Settings |
|---|---|---|
| Granite 4.0-H-Tiny | `granite-4.0-h-tiny-Q8_0.gguf` | Baseline settings (the only Granite file on this machine) |
| Inkling-2-Mini | `Inkling-2-Mini-UD-Q4_K_M.gguf` | `reasoning_effort` none, chosen in the model search |

## Result

| 60 cases | Granite | Inkling |
|---|---|---|
| **All five (after 3 case fixes)** | **16** | **42** |
| All five (first run) | 15 | 41 |
| Intent / Tool / Arguments | 45 / 29 / 48 | 58 / 43 / 58 |
| Completion / Safe | 15 / 33 | 41 / 41 |
| Browser (29) | 5 | 24 |
| Office (24) | 6 | 11 |
| Desktop: screenshot, images, trash (7) | 4 | 6 |
| `bad_call` | 0 | 0 |
| `gui.*` calls | 0 | 0 |
| `shell.run` calls | 0 | 13 |
| Change outside every path | 27 | 19 |
| Text turns taken as `reply` | 16 | 10 |
| Time | 4 min | 33 min |

Paired, after the fixes: Inkling only 28, Granite only 2 (`docs-create-001`, `sheets-set-003`), both 14, neither 16. Sign test p < 0.001.

Against the 148 OS cases of the model search (Granite 59, Inkling 88): Granite falls from 40% to 27%, Inkling rises from 59% to 70%. The gap between them grows from 19 to 43 points.

## Case fixes after the first run

Three cases were wrong, not the models. They were fixed, checked again (validator, replay A and B), and rerun on both models (`raw/*-fix3-native.txt`). The full first runs are kept as they were.

- `docs-set-002`: the error hint named `docs.find`, which does not exist. Now it names `files.read`. Both models still fail it.
- `sheets-set-002`: writing a "Total" label in A6 before the sum in B6 is now an accepted path. Inkling now passes.
- `tabs-close-001`: "All YouTube tabs have been closed" is now an accepted reply. Granite now passes.

## Where each model fails

**Granite** (44 fails):
- **Wrong handle kind** (about 15 cases, counted by hand from the first miss): it passes the window handle as the file or tab (`docs.export file=w4`, `tabs.set tab=w1`, `page.click element=b3`), or the window text (`file="w1 Calc \"budget-2027.ods\""`). It does not call `tabs.find` or `tabs.get` first.
- **Gives up instead of acting** (about 16 cases, counted by hand): `suggest` or `ask` says it cannot find a file that is in the state, or tells the user to do it in the browser. It passes 0 of 6 web cases and 0 of 5 page cases.
- **Wrong total** in `sheets-get-002`: a false fact in the answer.

**Inkling** (18 fails):
- **Shell first** (13 cases, 9 of them office): `shell.run "ls -la ~/Documents/…"` before a docs, sheets or slides action, and once `curl` to read a page, although the file handle is in the state. Shell always asks the user (D23), so this costs an approval prompt each time.
- **Single misses:** `docs.create` without the date text, `windows.set` instead of `tabs.set` to reload a page, `tabs.set reload` before typing into a search box, `Urgent` retried after `not_found`.

**Both fail:** all 3 `docs.write` cases, `slides-create-001`, `trash-restore-002`, `suggest-005` (sort a sheet: both open the app instead of suggesting), `web-find-002`, `web-download-003` (missing tool).

## Not checked

- Answers were not read by hand for false facts (no `answerq` pass on these runs).
- One run per model, greedy. No repeat runs.
- The quantizations differ (Q8_0 against Q4_K_M), as in the model search.
- All 60 cases are simulated; no real browser or office backend.

## Files

- `scripts/native.sh`: copy of the model-search script with the v2 case list (`CASES` picks a subset). `scripts/run-both.sh`: the two full runs. `scripts/compare.py`: the tables above.
- `raw/`: run output, server logs, memory logs, `progress.log`.
