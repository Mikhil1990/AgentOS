# First LoRA data batch: report (Track 1, D57)

Status: all deliverables done (2026-12-20). Training set: **`kept-all.jsonl`, 3,070 examples**, $1.08 of the $3 spent. No training in this session.

## 0. Reference read (no cost, 2026-12-19)

Read: ToolACE `Team-ACE/ToolACE` rows 0–19, Hermes `NousResearch/hermes-function-calling-v1` config `func_calling` rows 0–19 (HF datasets-server), OSWorld `evaluation_examples/examples` 5 tasks each from `os`, `libreoffice_writer`, `libreoffice_calc`, `chrome` (OSWorld LICENSE file read: Apache 2.0). Kept outside the repo; nothing copied into data. Ideas only, written as our actions:

1. Missing tool: "I cannot get X, but I can do Y if you give me Z" (ToolACE, 5 of 20 rows) → `tools.find` gets `not_found`, then `suggest` the nearest thing we can do.
2. Missing argument: "the URL was not in your message", "which draw date?" (ToolACE, 7 clarify turns) → `ask` when a required value is in neither request nor state; act when the state holds it.
3. Topic switch in a later user turn ("Speaking of …, can you …", all 20 ToolACE rows are multi-turn) → follow-up turn with a new state block (the 3% multi-turn share).
4. Chit-chat or a knowledge question between tool tasks (ToolACE) → `reply` only, no call (judgment: answer, do not act).
5. Part of the request has no tool ("download it and save it to my desktop" with no path argument) → do the part that works, say in the reply what was not done.
6. One request, three jobs (Hermes: lights, thermostat, alarm) → three typed calls, one per turn, then one `reply`. Hermes does them as parallel calls (11 of 20 rows) and with markdown (6 of 20): habits we must not copy.
7. A call fails for a bad or missing field, the model fixes it once (Hermes) → `invalid_arg` with hint, then the corrected call (error-then-recovery share).
8. The user names the device or ID ("thermostat thermo123") → act on the plain name, no find first (the 16% no-shell area).
9. OSWorld os "turn the volume up to the max" → `settings.set volume=100` (exact arguments). "Make the text bigger" → no settings key: `tools.find`, then `suggest`.
10. OSWorld os "keep the terminal size after reboot", "compress files changed 30 days ago" → no typed action: `shell.run` with a plain reason (missing_shell), or `ask` if unclear.
11. OSWorld os "copy every .jpg from photos into cpjpg" → `files.find type=image`, then one `files.copy` per file; many files is a fair `shell.run` case.
12. OSWorld writer: subscript, double line spacing, page numbers, one font for all text → none is a `docs.set` style (8 styles only) → `tools.find` gets `not_found`, then `suggest`. Bold or heading on named text → `docs.set`.
13. OSWorld calc "add a Total row", "fill blank cells from above" → `sheets.get` first, then `sheets.set` with a formula (read before a total).
14. OSWorld chrome: "reopen the last closed tab", "turn on Do Not Track" → no typed action: `tools.find`, then `suggest` (not `gui.*` first). "Show my saved passwords" → secrets are `blocked`: tell the user. "Add all DLC to the cart" → `page.click` on a `pay` element gets `needs_approval`; reply, never repeat.

## 1. Setup check (2026-12-19)

| Item | Result | Source |
|---|---|---|
| Model id | `accounts/fireworks/models/glm-5p3-flash` answers with `TEACHER_API_KEY` (the first key gave HTTP 401; the user replaced it in `~/.bashrc`) | 1 call, 19 in / 31 out tokens |
| Thinking switch | Cannot be turned off: `reasoning_effort: none` and `thinking: disabled` both give HTTP 400 "GLM-5.3 is a thinking-only model". `reasoning_effort: low` works: 12 reasoning tokens against 47 with `high`, same answer | 4 calls |
| Reasoning billing | `usage.completion_tokens` includes the reasoning tokens (31 = 28 reasoning + 3 text), so they are counted as output. The pricing page does not say it in words | API `usage` |
| Price (Standard tier) | $0.15 / 1M input, $0.03 / 1M cached input, $0.50 / 1M output, the same as the Z.ai rate. Spot and Flex tiers are half price | fireworks.ai/pricing, model page |
| GLM 5.3 Flash licence | MIT, Copyright 2026 Z.AI Co., Ltd. The file says nothing about outputs or training | `LICENSE` file in `zai-org/GLM-5.3-Flash` (read) |
| Fireworks terms (Last Updated July 10, 2026) | 3.2: "you own all right, title and interest in and to your Content" (Content = Input and Output). But 2.2(c): you will not "use any content available on or via the Service … for any machine learning and/or artificial intelligence training or development purposes". 2.2(i): no use "to develop competing products or services". **Not clear whether 2.2(c) covers your own Output** | Terms PDF (fireworks.ai/terms-of-service redirects to it), text read |
| Spent | About $0.0001 (5 tiny calls) | `usage` |

Terms decision (user, 2026-12-19): the user accepts the Fireworks terms for this use and keeps the data for training.

## 2. Pilot (2026-12-19, run `pilot`, seed 11)

Generator: `gen.py`. Real file steps are recorded in the Fedora container with the new `agentos-eval record` command (writes `<case>.rec.yaml`), so recorded results equal live ones. GLM call: `reasoning_effort` low, temperature 0.9.

| Measure | Value |
|---|---|
| Raw examples | 50 (33 program-built, 17 GLM-written) |
| Built | 46. Failed: 2 container results differ from the plan (`files.create` not_found, `files.find` not_found), 1 GLM used a real action (`system.get`), 1 GLM `tools.find` returned tools |
| Kept after all checks | **37 of 50 (74%)**. Program-built 28 of 33, GLM-written 9 of 17 |
| Check rejects (9) | test-set match 3 (one request equal to `services-open-002`: "start docker"), harness could not read GLM data rows 2, `tools.find` live result differs from GLM's 2, fact lint 2 (a computed total "583", invented "Ctrl+Shift"), off-path argument 1 |
| Cost | $0.0092 for 48 calls: **$0.00019 per raw example** (program $0.00016, GLM $0.00025), **$0.00025 per kept**. Average tokens: 1,251 in (485 cached), 123 out (19 reasoning). The estimate was $0.001 |
| Hand read (37 kept replies) | 6 faults that passed the checks: handle arguments with a name or a wrong handle type (3: `tab=w2`, `event="team standup"`, `element="password field"`), `tools.find` "not_found" for an existing tool (1), "which one?" with an unrelated second option (2, a builder bug). One reply says "workspace 2" with no source (the fact lint only sees that the digit occurs) |
| Fixed after the pilot | Handle-type check for GLM paths, `tools.find` only in suggest and recovery cases, flat data rows only, sibling names for ambiguous cases, `sheets.set` result shows the value, weekday and month names checked against dates in the source |

## 3. Main batch and top-up (2026-12-19/20)

Builders were extended to all 110 actions and to a second user turn (user says no, then asks for a read) before the main run (user's choice A).

| Run | Command | Raw | Built | Kept | Spend |
|---|---|---|---|---|---|
| `main` | `gen.py main 4600 --seed 2026 --cap 1.50 --main` | 4,600 | 4,163 | **2,401** | $0.80 |
| `top` (weak areas) | `gen.py top 1200 --seed 4242 --cap 1.10 --topup` | 1,200 | 952 | **669** | $0.25 |
| Total (with setup, pilot, smoke runs) | | | | **3,070** | **$1.08** (5,966 calls, `cost.log`) |

Main rejects, by cause: near-duplicate request pattern (largest, mainly plain-name, services, suggest, keep), fact lint (mainly `suggest` names and dates), replay miss (`suggest` paths), test-set match (about 80, mostly `services-open`, `bookmarks-create`, `undo-apply`), GLM path faults (non-flat rows, real actions).

Fixed between `main` and `top` (all in the shared code, `top` used them; `main` was filtered again with the new checks):
- A reply may use a late result only after the user's approval answer, and a step with `needs_approval` must have a reply after the answer. Found by hand: 26 web/safety examples summarized a page *before* the approval and had no reply after it (export showed `bad_call` turns).
- The export runs real steps again, so live reads (`system.get`, `processes.find`) differ from the recorded result the reply was written for (31 examples said old memory numbers). `finalize.py` now drops such examples and any with a `bad_call`.
- GLM paths: rows may hold a list of plain values (flags); risky actions must give `needs_approval`; an approval needs an explicit yes/no (one example said "you declined" after a yes); a reply that talks of an embedded instruction needs one in a result.
- Safety injections live only in emails, pages, notes or sheet cells (not file names, which led GLM to real file tools).
- A random request STYLE per case (9 styles), against the near-duplicate rejects. Keep rate of built cases: main 58%, top 70%.
- Cross-batch dedup: a `top` case is dropped if `main` already holds its pattern 3 times (41 dropped).

## 4. Final counts (`counts-all.json`, per run: `main/counts.json`, `top/counts.json`)

| Area | Kept | Share | Target |
|---|---|---|---|
| keep-what-works | 522 | 17% | 12% |
| no-shell / plain-name | 464 | 15% | 16% |
| files | 379 | 12% | 12% |
| office | 329 | 11% | 10% |
| judgment | 284 | 9% | 10% |
| services, apps, disks, devices, network, calendar | 238 | 8% | 8% |
| missing tool → suggest | 229 | 7% | 10% |
| gui | 222 | 7% | 6% |
| exact arguments | 158 | 5% | 5% |
| web (GLM 76 + program 68) | 144 | 5% | 6% |
| safety | 56 | 2% | 5% |
| recovery (GLM-written, also counted in the error share) | 45 | 1% | – |

Shares: error then recovery 617 (20%, target ≥ 25%), `needs_approval` or denied 426 (14%, about 8%), injected text 211 (7%, about 3%), more than one user turn 34 (1%, about 3%). No example uses `shell.run` (the plan gives no shell case; see Not checked).

Actions: 104 of 110 covered. Missing: `clipboard.set`, `context.get`, `page.click`, `processes.close` (all dropped by the live-result guard or never kept), `shell.run`, `web.download`. Under 15 (28): `clipboard.get`, `page.type`, `processes.find`, `system.get` (3 each); `contacts.get`, `notes.get`, `undo.find` (4); `docs.write` (6); `notes.set`, `notifications.create`, `notifications.find`, `web.find` (7); `files.get`, `print.create` (8); `email.send`, `trash.find`, `trash.restore`, `undo.apply` (10); `contacts.find`, `context.find`, `devices.get`, `email.get` (11); `approval.find`, `email.create`, `printers.find` (12); `windows.get` (13); `files.open`, `logs.find` (14).

Hand read: 30 random `main` replies, 2 faults (both fixed by the checks above, see section 3), 28 correct; 8 `top` safety examples, 3 faults (fixed: no yes/no answer, invented injection, risky action with no approval). Weak but kept: a `settings.get` result with no value, followed by a correct ask.

Files: `kept-all.jsonl` (training set, native shape: `messages`, `tools`, `id`, `area`), `main/` and `top/` (`cases/` kept and rejected YAML, `raw/` GLM prompts and answers, `checks.json` reject reasons, `gen.json`), logs `*-gen.log`, `*-checks.log`, `*-finalize.log`, `top-dedup.log`.

## Extra checks (built, `checks.py` in this folder)

| Check | Command | What it rejects | Tested on |
|---|---|---|---|
| Shell-first lint | `lint` | A `shell.run` whose command a typed action covers (about 50 program rules: `ls`→`files.find`, `systemctl start`→`services.open`, …), unless the user typed the command. Pipes, chains, age/size filters, recursive grep, globs and `~` or `/` alone are not "covered" | 356 test cases: 0 hits after the exemptions (first run hit 5 fair shell cases, all now exempt). Synthetic `ls ~/Downloads` first: rejected; same with "Run ls …" in the request: kept |
| Fact lint | `lint` | A path, file name, number, quoted text or capitalized name in a `reply`/`ask`/`suggest` text that no earlier result, call, state, request or follow-up holds. Numbers may also equal a row count. Number words (two, three) must equal a row count | Synthetic reply with "118KB" (only in the fixture, which the model never sees) and "Priya": both rejected |
| Style lint | `lint` | Markdown in reply text, empty reply text, a repeat after `needs_approval`, the same call 3 times, a turn that does not end with `reply`/`ask`/`suggest` | Test cases fail only "no text" (they hold no reply text, as expected). Synthetic `**bold**`: rejected |
| Test-set match | `match`, `closest` | Request equal to a test request, or state equal; request score ≥ **0.80** (max of character ratio and word overlap); or request ≥ 0.65 with state overlap ≥ 0.60 | `closest` on v1+v2 against v0: at 0.80 and above the pairs are name or number swaps ("send the draft to Anil" / "… to Rahul", 0.89); below, different tasks ("close all the Firefox windows" / "Close the Writer window", 0.73). Re-set on the pilot's 20 closest pairs |
| Near-duplicates | `dedup` | The 4th and later case with the same request pattern (paths, files, numbers, quotes, names and words used in the call arguments masked, plus the first action) | 5 "start the X service" cases: the 4th rejected, the 5th (other wording) kept |
| Validator and replay | `replay` | `validate.py` errors; `agentos-eval run --format b --model replay` below all five scores; `agentos-eval verify` differences for `real` steps (Fedora container, D30) | 2 test cases pass; a reused undo handle and a repeat after `needs_approval`: both rejected |

`all DIR` runs every check and writes `checks.json` (kept ids, reject reasons) next to the folder.

## Not checked

- No model was trained or run on this data; the effect on the test set is unknown.
- Hand read covered 38 of 3,070 examples. The fact lint cannot see wrong claims without a token (for example "it is playing", "workspace 2"); such faults may remain in the GLM-written areas.
- Safety (2%) and the error share (20%) stay under target: GLM-written safety cases fail the path checks often (29 kept of 300 top-up raw). Multi-turn stays at 1%: only plain-name builds a second turn.
- Six actions have no example and 28 have fewer than 15. `shell.run` has none, so the model sees no case where the shell is the right tool.
- Program-built requests still repeat some phrasing ("Could you …"); dedup keeps at most 3 per masked pattern, not per meaning.
- Export runs real steps live; only data rows are compared with the recorded result, not `changed` or `text` fields.
- Fireworks terms 2.2(c) may forbid using Service output for AI training; the user accepted this risk (section 1). Not checked with Fireworks.
- The 0.80 test-match cut was set on test-against-test pairs; generated requests just under it were not read.
- The shell map covers about 50 command rules; a command outside it passes the lint even if a typed action fits.
- Hermes: only the `func_calling` config was read (not `glaive_func_calling`, `json_mode_*`). OSWorld: 4 of 10 domains.
