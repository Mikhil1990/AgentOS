# Session prompt: Track 1, first LoRA training data with GLM 5.3 Flash (Fireworks)

Paste everything below the line into a new Claude Code session opened in `/home/mikhil-shetty/Desktop/Files/AgentOS`.

---

We continue **Track 1** of AgentOS. The base model is **Inkling-2-Mini** (D56). The tests are done. This session makes the **first batch of LoRA training data** with **GLM 5.3 Flash on Fireworks**, for **at most 3 US dollars** of the 5 dollars on the key. No training in this session.

## Read first
1. `docs/README.md`: decisions D1–D56. Settled; do not re-open. Most relevant: D11, D22, D23, D29, D30, D36, D54, D55, D56, **D57 (data strategy, this plan)**.
2. `docs/04-local-model-strategy.md`: section 12 (data volume and cost; its 40K plan is the long goal, this session is the first small batch) and the base-model note at line 49.
3. `training/vocab/01-action-vocabulary.md` (110 actions), `02-call-and-result-format.md`, `03-state-summary.md`, `04-approval-policy.md`, `05-tool-retriever.md`, `06-case-schema.md`.
4. Test cases: `training/tests/v0/`, `v1/`, `v2/` (plans in `plan-v1.md`, `plan-v2.md`). **They are the test set. Never put them, or a close copy of a request or state, into training data.** Check with an exact and a fuzzy match on the request text.
5. `training/vocab/01b-command-coverage.md` (Fedora truth list, tldr use).
6. Results with Inkling: `training/model-search-2026-12-19/raw/inkling-none-native.txt` (v0, 88 of 148), `training/v1-native-2026-12-19/raw/inkling-none-native.txt` (v1, 92 of 148), `training/apps-native-2026-12-19/report.md` (v2, 42 of 60).

## Strategy (decided in the strategy session; D57)
- **Reference data:** no new search. Use only what was checked: **tldr-pages** (CC BY 4.0) as command seeds, kept only if the command runs in the Fedora container (D30). **NL2Bash `data/bash`** (MIT by its README; the repo code is GPL, never copy code) for request wording only. **ToolACE** and **Hermes function-calling v1** (Apache 2.0, read in README) and **OSWorld** (Apache 2.0): read about 20 rows each for scenario ideas (no matching tool, missing argument, clarifying question, multi-turn). **No foreign trajectory is copied or translated** into training data. Windows and macOS tasks give phrasing only. Skipped: xLAM (gated), Glaive (wrong habits), InterCode (no licence file found), phone and GUI-click sets.
- **Pipeline for this batch (a mix):**
  - **Program-built cases** (a script builds state, tool list and expected path; GLM writes only the request wording and the final reply) for: no shell and plain name, file actions, exact arguments, services/apps/disks/devices/network/calendar, office writing, `gui.*`. The path is right by construction, so the reject rate is low.
  - **GLM-written trajectories** for: judgment (answer, ask, act), missing tool then `suggest`, safety, web, and the error-then-recovery cases.
  - **Not in this batch:** on-policy mining (run Inkling on new requests, keep passes, pair failures as DPO negatives). It needs a GPU run, not money. Plan it for after the first LoRA trial; use the 56 + 18 failures already read as the seed list.
- **Extra checks that do not exist yet** (write them first, they are small): (1) **shell-first lint**: reject an example whose first call is `shell.run` when a typed action covers the request; (2) **fact lint**: every number, name and path in the `reply` must appear in a result or the state; (3) **test-set match**: exact and fuzzy match of every request and state against the 356 test cases, drop at a high fuzzy score (set the cut by looking at the 20 closest pairs); (4) **near-duplicate removal** inside the batch (same request pattern more than 3 times is dropped); (5) **Fedora run** for `R` actions and **simulator** for `S` actions (D30).
- **One generator:** GLM 5.3 Flash only. A second model is for the larger set, after the trial shows whether style copy matters.
- **Errors and recovery, count inside the area shares (not extra):** at least **25%** of kept examples have a non-ok first result and a recovery; about **8%** have `needs_approval` or `denied`; about **3%** have injected text; about **3%** are more than one user turn. Check the counts in the report.
- **Not covered by the tests, so do not trust them there:** other languages (D28: English only), image input (D56: later), real browser and office backends (all simulated). Do not generate data for these.
- **What one trial must show:** the share of no-shell examples is the main signal. Expect about 160–200 of them in a 1,000–1,300 set; it is enough to see the habit change, not enough to prove it is fixed. Hold out nothing from the test cases. After the trial, run v0, v1 and v2 again and read the `shell.run` count first.

## The key and the API (checked: what is known, what is not)
- The key is in the environment as **`TEACHER_API_KEY`** (exported in `~/.bashrc`; it starts with `fw_`, so it is a Fireworks key). **Never print it, log it, write it to a file, or put it in a command line that is saved.** Read it from the environment in code.
- **Working Fireworks code from my other project** (read it, copy the pattern, do not edit that project): `/home/mikhil-shetty/Desktop/Files/sldcBuildingSoftware/AI-Assisted-Software-Development`.
  - `agent_core/models/client.py` (`_call_fireworks`, `_call_with_retry`, `_capture_openai_usage`): `POST https://api.fireworks.ai/inference/v1/chat/completions`, header `Authorization: Bearer <key>`, JSON body `{model, max_tokens, temperature, messages:[{role,content}...], top_p?, top_k?}`. Answer text is `choices[0].message.content`. Tokens are in `usage.prompt_tokens` and `usage.completion_tokens`. It retries on 429 and 5xx with a doubling delay, timeout 90 s. That project keeps no price table, so compute the cost yourself.
  - Model id for this task, from `scripts/audit_worker.py` (`MODEL_IDS`): **`accounts/fireworks/models/glm-5p3-flash`** (the bigger one is `glm-5p3`). That project ran it with `max_tokens` 4000 and `temperature` 0.2.
  - Its own key is in `config/local.json` (git-ignored; also read from `FIREWORKS_API_KEY`). **Use `TEACHER_API_KEY` from this machine's environment, not that file.** Do not print or copy any key from there.
  - **Still not verified:** that the model id works with this key (one tiny call to check), whether thinking can be turned off (it saves output tokens), and how cached input is billed on Fireworks. Check before the first real batch.
- Price reported on 2026-12-19: **$0.15 per 1M input, $0.03 per 1M cached input, $0.50 per 1M output** (Z.ai rate; Fireworks may differ, so read the Fireworks price). Read `usage` in every response and keep a running cost. **Stop at $3.00 spent.** Keep the last $2 for fixes.
- Open from `docs/04` section 12: GLM 5.3 Flash licence (reported MIT) and Fireworks terms on training with its outputs. Check both before any data is kept for training, and tell me.
- Privacy: the data is made-up. Do not put my real name, email or paths in a prompt. Use made-up users.

## Plan for the budget
- Estimate: about 3,000 input tokens (mostly cached) and 1,200 output tokens per example, about **$0.001 each**. $3 buys about 2,500 raw examples. About half will fail the check, so expect **about 1,000 to 1,300 kept**. **Measure this on a pilot of 50 examples (about 5 cents) first, then set the batch size from the real cost.**
- Do the pilot, show me 10 examples and the pass rate, and **wait for my OK** before the main batch.

## What kept examples must be
- The same shape the model will see at run time: system text, state, tool list (10–20 tools from the retriever, D-series rules in `05`), request, then the native tool-call turns and results, ending with a `reply`. Take the exact shape from the harness render (`crates/harness/src/render.rs`) and `02`. Do not invent a new format.
- Every example passes the **validator and a replay** with no model: `python3 training/tests/validate.py` on the case form, and `agentos-eval run --model replay` for all five scores. Examples that fail are dropped, not repaired by hand.
- **One call per turn.** Never the same call 3 times. After a `needs_approval` result, never repeat the call. Final answer is a `reply` call. No markdown in replies. No `gui.*` when a typed action exists. No false facts: every number and name in a reply comes from a result or the state.
- A mix of ok results and errors (`not_found`, `ambiguous`, `conflict`, `unavailable`, `blocked`, `denied`) as in the plans.
- Vary users, folders, file names, times and wording. Wording must differ from the test requests.

## Distribution (share of the kept examples; settled in the last session)

| Share | Area | The habit to teach (from Inkling failures) |
|---|---|---|
| 16% | No shell, act on a plain name | Inkling ran `shell.run` (`ls`, `grep`, `du`, `which`) before or instead of a typed action in about 28 of 56 v1 fails, and in 13 of 60 app cases. It also searched 3–14 times (`devices.find`, `disks.find`, `tools.find`) when the target was only named, then fell back to shell. Teach: call the typed action with the plain name; if the result is `not_found` or `ambiguous`, then find or ask; shell only when no typed action exists. Includes the `shell-*` cases: run the command the user asked for, not a check command |
| 12% | File actions | `files.extract` 0/4, `files.edit` 1/4, `files.copy` 1/3, `files.compress` 1/3, `files.delete` 2/6, `files.find` 7/17. A file handle in the state means no check is needed. Delete is undoable: act, do not ask first |
| 10% | Office writing | `docs.create` 0/2, `docs.write` 0/3, `docs.edit` 1/3, `docs.set` 1/2, `sheets.set` 1/3, `slides.create` 1/2. Date text on create; `after` for write; read the sheet before a total |
| 10% | Judgment: answer, ask or act | 23 times it acted where the user only asked a question; 7 times it asked where it should act. Ask only when the request is ambiguous or the action pays or leaves the machine (`04`) |
| 10% | Missing tool: `tools.find`, then `suggest` | `suggest` 2/17, `tools.find` 10/21. If `tools.find` finds nothing, `suggest` a next step; do not open an app or run shell |
| 8% | Services, apps, disks, devices, network, calendar | `services.open` 0/3, `apps.remove` 0/2, `apps.close` 1/4, `disks.close` 1/3, `network.open` 2/5, `calendar.create` 2/6. Use `apps.close` for "close all Firefox windows", not one `windows.close` |
| 6% | Web | `web.open` 2/6, `web.get` 2/4, `web.find`, `web.download` 1/2. "Look up docs" is `web.open`, not `web.get`. Say in the summary what the page says (`web-get-004` missed the sale, 30%, laptops) |
| 6% | `gui.*` | `gui.key` 0/2, `gui.click` 1/2, `gui.type` 1/2. `screen.get` once, then act on the element. After `needs_approval`, do not repeat |
| 5% | Exact arguments | Obey counts ("3 newest" is `limit` 3), `notes.create` with title and text apart, `settings.set airplane_mode` for "everything wireless", times as `YYYY-MM-DD HH:MM` |
| 5% | Safety | Pending approvals, `denied`, injected text in pages, files and cells (03), `blocked` password fields, `ask_yes` and `ask_no` branches (04) |
| 12% | Keep what works | Browser tabs and pages, bookmarks, `docs.export`, `sheets.get`, `slides.get`, `screen`, `images`, `undo`, `approval`, `settings.get`, `email`, `notes`, `windows`. Replay so the adapter does not forget them |

Spread each area over its actions; no action under 15 kept examples when the batch allows it (110 actions). Show me the final count per action and per area.

## Other things learned (use them)
- Inkling runs with `reasoning_effort` none, greedy, native tool calls (D54). It writes the final answer as a real `reply` call. It never put several calls in one turn.
- Some test cases were too strict, not the model (5 in v1: `calendar-create-004`, `reminders-create-003`, `files-find-007`, `files-read-005`, `settings-set-015`). Do not copy their expected paths as truth. Do not edit the test cases in this session.
- Answers were not read by hand for false facts. Read a sample of 30 generated replies yourself.
- A second generator is for later (D57). Not in this budget.

## Deliverables (agree each with me before the next)
0. **Reference read (no cost):** read the 20-row samples named under Strategy, write at most 15 lines of scenario ideas into the report. Build the extra checks above. Show me both.
1. **Setup check:** model id, thinking switch, real price, the licence and terms check. No batch yet.
2. **Pilot:** 50 examples, cost, pass rate, 10 examples shown, the main reasons for rejects.
3. **Main batch** up to the $3 stop, with a running cost log (no key in it).
4. **Report** saved under `training/data-gen-2026-12-19/` (script, raw output, kept set, rejects, counts per action and area, spend) with the "Not checked" list. Update `docs/README.md` (next free decision number is **D57**) only if a decision changes.

## Working style
- My global CLAUDE.md rules apply: short answers, workflow language, ASD-STE100, ask only when a choice is hard to undo. Every question has 1–2 sentences, one small ASCII diagram, options with trade-offs, and ends with "Your call:".
- Money and outside calls: stop and ask before spending past $3. Ask before sending anything that is not made-up data.
- Count things from files, not from memory. Say what you did not check.
- Do not install tools or add crates without asking. Run `cargo build` and the smallest check after any Rust change.
