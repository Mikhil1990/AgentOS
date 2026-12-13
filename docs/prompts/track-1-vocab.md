# Session prompt: Track 1, OS action vocabulary v0

Paste everything below the line into a new Claude Code session opened in `/home/mikhil-shetty/Desktop/Files/AgentOS`.

---

We continue **Track 1** of AgentOS. This session writes the **model–OS contract specs** (Track 1 items 3–7). No code yet. A later session writes test set v0 from these specs.

## Read first
1. `docs/README.md`: decisions D1–D37. Settled; do not re-open unless I ask. Most relevant: D23–D27, D29, D32–D37.
2. `docs/04-local-model-strategy.md`: section 7 (model–OS contract, dataset rules) and section 12 (data volume and cost).
3. `docs/03-system-architecture.md`: section 5 (actions and undo) only.
4. `docs/prompts/track-1-kickoff.md`: the Track 1 rules and machine facts.

## What was decided in the planning session (2026-12-03)
- **Models (D32):** Granite 4.0-H-Tiny (7B / 1B active, Apache 2.0) and Ling-mini-2.0 (16B / 1.4B active, MIT). ZAYA1 dropped. SOTA models are comparison only.
- **Handles (D33):** state summary and results give resources short handles (`f3`, `w2`). The model passes a handle or a real path. Resources go in arguments, never in the action name.
- **Settings (D34):** one `settings.set(key, value)` with a fixed key list; the OS checks values.
- **Result hint (D35):** optional 5th result field, `hint`, written only by the OS from a fixed template per error code. On `denied`, fixed text: the user said no, do not try another way.
- **Naming (D36):** use the names most familiar to the base models (common verbs and argument names). Be different in structure, not in names.
- **Neutral storage (D37):** cases are stored in a neutral structured form and rendered into the call format. The baseline compares two call formats (key=value line and JSON-style).

## What we learned from others (ideas only, never copy code)
- **Tilo (AGPL, D31).** Keep: one registry (the tools the model sees = published actions), each action has a kind (read / edit / privileged), refusals carry a code and next steps, undo per call and per author. Avoid: resource inside the action name (`app/resource#action`), one action per setting key, browse-then-act (`ls` → `do`), an extra language for the model, no shell fallback, team/workspace concepts.
- **TinyAgent (Berkeley 2024):** 1.1B model, 16 macOS tools, small classifier for tool retrieval, ~40K examples, ~80% success. Closest prior work.
- **PA-Tool (ACL 2026):** familiar names give up to +17% accuracy for small models. Basis for D36.
- **Compact schema studies (2026):** JSON tool descriptions break small models above ~15 tools; compact descriptions help. Compact call formats did not reliably beat JSON. Grammars fix syntax but allow valid-but-wrong calls. Basis for D37.
- **Octopus v2:** one special token per tool. A later speed-up, not now.
- **Apple App Intents / Android AppFunctions:** OS-defined domains now, app-declared actions later.
- **UFO2 (Microsoft):** APIs first, GUI fallback, about half the steps.

## Deliverables of this session, in order (agree each with me before the next)
Put them under `training/vocab/` (D19).

1. **Action vocabulary v0** (item 3). A `domain.verb` grid with the same verbs in every domain. Domains: files, apps, windows, settings, context, approval, undo, plus meta actions `ask`, `reply`, `suggest`, `undo`, `tools.find`, `shell.run(command, reason)`. For each action: arguments (few, flat, enums over free text), kind (read / change / risky), undoable yes / no, error codes, and the hint template per error code. Mark which actions run for real in the Fedora container and which only in the simulator (windows, apps, Bluetooth, settings).
2. **Call format and result format** (item 4). Two candidate call formats (key=value line and JSON-style), one call example and one result example each. The result has ok / error code / changed state / undo id / optional hint.
3. **State summary template** (item 5): fixed sections (time, active app and window, open windows with handles, recent files, selection, pending approvals, last actions), 300–800 tokens, with one full example.
4. **Approval policy stub** (item 6): a table from action kind to allow / ask / deny, and how a test case states the simulated user answer.
5. **Tool retriever stub** (item 7): how a case gets its 10–20 tools (right tools + distractors), how "missing tool" cases drop the right one, and the 10 / 30 / 100 tool runs.
6. **Neutral case schema** (D37): the structured form a test or training case is stored in (state, request, offered tools, expected calls, simulated results, check), with 3 examples: a simple one, a denied one, a missing-tool one.

## Still open (ask me when it matters, not before)
- Small LoRA trial before the go / no-go verdict, or prompt-only baseline?
- SOTA comparison: cloud models (synthetic cases leave the machine) or local only?
- `git init` now?
- Bulk data later via GLM 5.3 Flash (Fireworks). Verify its licence (reported MIT) and Fireworks terms on training with outputs before use.

## Working style
- My global CLAUDE.md rules apply: short answers, workflow language, ask only when a choice is hard to undo.
- Do not install tools yourself.
- Check facts on the web before relying on them.
- Update `docs/` when a decision changes or a new one is made (next free number: D38).
