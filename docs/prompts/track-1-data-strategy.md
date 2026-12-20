# Session prompt: Track 1, decide how to generate the LoRA training data (discussion only)

Paste everything below the line into a new Claude Code session opened in `/home/mikhil-shetty/Desktop/Files/AgentOS`.

---

We continue **Track 1** of AgentOS. The base model is **Inkling-2-Mini** (D56). The tests are done and show where it is weak. Before we spend money on data, this session **decides the strategy**: where examples come from, which open data we use as reference, and how every example is checked. **Discussion and research only. No API calls that cost money, no data generation, no training, no new crates.** A separate prompt (`docs/prompts/track-1-data-gen.md`) will run the first batch afterwards; this session may change it.

## The question I want answered
We looked at some open sources before (see `training/vocab/01b-command-coverage.md`: tldr-pages, TinyAgent, OSWorld, MCP servers, XDG portals; NL2Bash was left undecided). **Should we look for more open data first** (Windows, macOS, Linux, Android, browser, office, function-calling sets), and then use it as **reference** while we write Fedora-based data? Or is the reference we have enough? Give me a recommendation, with the cost of each path in time and money, and what could go wrong.

## Read first
1. `docs/README.md`: decisions D1–D56. Settled; do not re-open. Most relevant: D11, D22, D23, D29, D30, D36, D38, D39, D54, D55, D56.
2. `training/vocab/01b-command-coverage.md`: sources used so far and how (section "Sources", and "Cross-check with open sources").
3. `docs/04-local-model-strategy.md`: sections 7 to 12 (dataset, teacher distillation, training stages, data volume and cost; its 40K plan is the long goal).
4. `training/vocab/01-action-vocabulary.md` (110 actions), `02-call-and-result-format.md`, `04-approval-policy.md`, `06-case-schema.md`.
5. Results with Inkling: `training/model-search-2026-12-19/raw/inkling-none-native.txt` (v0: 88 of 148), `training/v1-native-2026-12-19/raw/inkling-none-native.txt` (v1: 92 of 148), `training/apps-native-2026-12-19/report.md` (v2: 42 of 60).
6. `docs/prompts/track-1-data-gen.md`: the first-batch plan, the percentage split and the API facts. Treat it as a draft for this session to confirm or change.

## What we learned (use it)
- **Inkling passes 222 of 356 cases (62%).** It is strong on browser tabs and pages, bookmarks, `docs.export`, `sheets.get`, `slides.get`, `screen`, `images`, `undo`, `approval`, `settings.get`, `email.get`. It is weak where the next list says.
- **Main habit to fix (about half of the 56 v1 failures): it runs `shell.run` (`ls`, `grep`, `du`, `which`) before or instead of a typed action**, even when the file handle is in the state. It also searches 3 to 14 times when the target is only named ("disconnect the keyboard", "mount the USB stick", "start docker"), then falls back to shell. Shell always asks the user (D23), so this costs an approval each time.
- **Judgment:** 23 times it acted where the user only asked a question, 7 times it asked where it should act (ask before an undoable delete, for example). It never suggests: `suggest` passes 2 of 17.
- **Weak actions (pass/total over v0, v1, v2):** `files.extract` 0/4, `files.edit` 1/4, `files.copy` 1/3, `files.compress` 1/3, `files.delete` 2/6, `docs.create` 0/2, `docs.write` 0/3, `docs.edit` 1/3, `sheets.set` 1/3, `services.open` 0/3, `apps.remove` 0/2, `apps.close` 1/4, `gui.key` 0/2, `context.get` 0/2, `web.open` 2/6.
- **Wrong tool or arguments (about 8 of 56):** `windows.close` where `apps.close` was needed, `notes.create` with the whole sentence as title, `settings.set wifi` for "everything wireless", wrong `limit`.
- **Repeats and web:** it repeated `gui.key` and `web.get` after `needs_approval`, and used `web.get` for "look up docs".
- **5 of the 56 v1 failures are case problems, not model problems** (`calendar-create-004`, `reminders-create-003`, `files-find-007`, `files-read-005`, `settings-set-015`). So the true v1 score is about 97 of 148.
- **Agreed split of the first kept set (6,000 examples was the target; the first batch is smaller):** 16% no shell and act on a plain name, 12% files, 10% office writing, 10% answer/ask/act judgment, 10% missing tool then `suggest`, 8% services/apps/disks/devices/network/calendar, 6% web, 6% `gui.*`, 5% exact arguments, 5% safety, 12% strong areas kept as replay.
- **Cost:** GLM 5.3 Flash on Fireworks, about $0.15 / $0.50 per 1M input / output tokens, about $0.001 per example. Key is `TEACHER_API_KEY` in the environment (never print it). A first batch is capped at $3 of $5. Working Fireworks code is in `/home/mikhil-shetty/Desktop/Files/sldcBuildingSoftware/AI-Assisted-Software-Development` (`agent_core/models/client.py`, model id in `scripts/audit_worker.py`).
- The test cases (`training/tests/v0`, `v1`, `v2`: 356) are the test set. **No training example may copy or closely paraphrase them.**

## Points to decide (give a recommendation for each, with the trade-off)
1. **More open data first?** Search the web for datasets and benchmarks that match our categories: tool and function calling (for example xLAM, ToolACE, Glaive, Hermes-style sets, BFCL), shell and command-line (NL2Bash, InterCode, tldr), computer-use and OS agents (OSWorld, Windows Agent Arena, AgentBench OS, Mind2Web, Android sets), office and browser tasks. **The names above are from memory: check that each exists, its size, what it contains, and its licence (file read, not the card).** Only Apache 2.0, MIT, CC BY or similar are usable (D22). Say which ones are worth it for our 110 actions, and which are not.
2. **How reference data is used.** Options to compare: (a) **request wording and scenario ideas only** (what users ask, which situations), then we write the Fedora trajectory ourselves; (b) **command seeds** (tldr, NL2Bash) that are kept only if they run in the Fedora container (D30); (c) **structure templates** from tool-call sets, translated to our action names and call format (D29); (d) **no direct reuse** of any foreign trajectory. Windows and macOS tasks are phrasing only (OS is Fedora). Say what each option gives and what it costs in effort.
3. **Generation pipeline.** Compare, for our weak areas: (a) **program-built cases**: a script builds the state, the tool list and the expected path (like our v0–v2 cases), and the teacher writes only the request wording and the reply; (b) **teacher-written trajectories** (GLM writes the whole case), checked by the validator and replay; (c) **on-policy mining**: run Inkling on new requests, keep what it passes (replay), and pair its failures with the correct path as DPO negatives (the failures we just read are exactly this); (d) mixes. Say which fits "no shell, act on a plain name" best, and which fits the judgment cases.
4. **Checks that decide "kept".** Validator and replay for all five scores; Fedora container run for `R` actions (files, shell, processes, system, `tools.find`); simulator for `S` actions (everything else, D30); duplicate and near-duplicate removal; match against the 356 test cases; a hand read of a sample for false facts. Say what is missing, and what each check costs.
5. **One generator or two** (`docs/04` section 12): style copy risk against cost. GLM 5.3 Flash only, or add one more cheap model for part of the data. Check the licence and the output-use terms of each (GLM 5.3 Flash: reported MIT; Fireworks terms on training with outputs are **not yet checked**).
6. **Size and stages.** First batch (about $3), then a short LoRA trial, then the larger set. What should the first batch contain so one trial tells us the most? Is a first set of about 1,000 to 1,300 kept examples enough to see the "no shell" habit change?
7. **Multi-turn and errors.** How many examples include a failed first result and a recovery, a `denied`, a `needs_approval`, injected text. Which of these the split already covers.
8. **Things the test cases do not cover** (so we should not rely on them): other languages (D28: English only), image input (D56: later), real browser or office backends (all simulated).

## Deliverables, in order (agree each with me before the next)
1. **Research summary:** one table of the open sources worth using, one line per source (what, size, licence checked yes or no, how we would use it, effort). A short "skip" list with reasons.
2. **Strategy:** your recommendation for points 1 to 8, short, with the trade-off for each. Ask me only where the choice changes cost or is hard to undo.
3. **Updated first-batch prompt:** change `docs/prompts/track-1-data-gen.md` to match what we decide (keep its API facts and split unless we change them). Do not run it.
4. **Record:** add the decision to `docs/README.md` (next free number: **D57**), and a short note in `docs/04-local-model-strategy.md` section 12 if the plan or the cost changes.

## Working style
- My global CLAUDE.md rules apply: short answers, workflow language, ASD-STE100, ask only when a choice is hard to undo. Every question has 1 to 2 plain sentences, one small ASCII diagram, options with trade-offs, and ends with "Your call:".
- Check facts on the web before relying on them; give sources. Count things from files, not from memory. Say what you did not check.
- No spending, no key use, no downloads of large files without asking. Do not print or copy any key.
- Save nothing outside `docs/` in this session unless I ask.
