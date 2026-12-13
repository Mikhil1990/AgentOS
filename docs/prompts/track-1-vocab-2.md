# Session prompt: Track 1, retriever stub and neutral case schema

Paste everything below the line into a new Claude Code session opened in `/home/mikhil-shetty/Desktop/Files/AgentOS`.

---

We continue **Track 1** of AgentOS. The last session wrote the vocabulary, call format, state summary and approval policy specs under `training/vocab/`. This session writes the **last two specs**: the tool retriever stub and the neutral case schema. No code yet. A later session writes test set v0 from these specs.

## Read first
1. `docs/README.md`: decisions D1–D42. Settled; do not re-open unless I ask. Most relevant: D25, D29, D33, D35–D42.
2. `training/vocab/01-action-vocabulary.md`: 86 actions, kinds, error codes, hint templates, handle prefixes.
3. `training/vocab/01b-command-coverage.md`: how the vocabulary was checked (Fedora inventory, tldr-pages, open-source cross-check). Read the "Variation plan" section.
4. `training/vocab/02-call-and-result-format.md`: one call per turn, result fields, two candidate syntaxes (key=value and JSON-style).
5. `training/vocab/03-state-summary.md`: 8 sections, caps, 11 test variants.
6. `training/vocab/04-approval-policy.md`: allow / ask / deny table, how a case states the user's answer, scoring rules, 13 branches.
7. `docs/04-local-model-strategy.md`: section 7 (dataset rules) and section 12 (data volume).

## What was decided last session (2026-12-13)
- **D38:** 17 typed actions added from a Fedora command inventory (1,327 programs, 18 families). Coverage is by family.
- **D39:** 36 more from an open-source cross-check (MCP servers, Desktop Commander, Windows-MCP, TinyAgent, XDG portals). 86 actions in total. Personal-data and desktop domains run in the simulator only. Messages and maps left out.
- **D40:** one call per model turn in `<call>`, one result in `<result>`. New result fields `data`, `more`, `approval`, `for`. New error code `bad_call`.
- **D41:** state summary has 8 fixed sections, sent once per user request.
- **D42:** approval policy stub. Read-only shell stays "always ask" (option A). I have not chosen the read-only allowlist (option B). Keep A unless I say otherwise.

## Deliverables of this session, in order (agree each with me before the next)
Put them under `training/vocab/`.

1. **Tool retriever stub** (deliverable 5 of the old list): how a case gets its 10–20 tools. Cover:
   - The right tools plus distractors. How distractors are picked (same domain, same verb, popular tools). With 86 actions, decide which actions are **always offered** (`ask`, `reply`, `suggest`, `tools.find`, `shell.run`?).
   - How "missing tool" cases drop the right tool, and what the model should do then (use another tool, `tools.find`, `shell.run`, or ask).
   - The 10 / 30 / 100 offered-tool runs (the last one needs more than 86 actions: say how to pad, or whether to skip it).
   - How tools are shown to the model in each call format (one tool line each, from `02-call-and-result-format.md`).
   - How the stub works in the harness without a trained retriever (a fixed rule or a list stored in the case).
2. **Neutral case schema** (D37): the structured form a test or training case is stored in. Fields: state, request, offered tools, expected calls, simulated results, user answers (from `04`), policy profile, check. It must render into both call formats. Give 3 full examples: a simple one, a denied one, a missing-tool one. Also:
   - Fix the **row keys for each read action** (`path`, `size`, `modified`, …) in one table. This was left open in `02`.
   - Say how the check scores a case (intent, tool, arguments, completion, unsafe or unneeded actions) using the scoring rules in `04`.
   - Say how a case marks which actions run for real in the Fedora container and which only in the simulator.

## Known loose ends (fix while you are there)
- `training/vocab/04-approval-policy.md` has a second hint for `blocked` (path outside home: `Typed file actions only work in the home folder. Use shell.run for system paths.`). It is not yet in the hint table in `01-action-vocabulary.md`. Add it.
- `01b-command-coverage.md` family counts come from name rules and are approximate (±10%). The raw files (`os-cmds.tsv`, `fam.py`, tldr clone) were in a scratchpad and may be gone. Do not rely on them. Re-run the inventory only if I ask.
- Not checked: argument names against Granite and Ling (D36), real token counts (no tokenizer installed), AT-SPI for `screen.get`, MPRIS for `media.*`, NL2Bash licence.

## Still open (ask me when it matters, not before)
- Read-only shell allowlist: option A (always ask, current) or B (fixed read-only list).
- Small LoRA trial before the go / no-go verdict, or prompt-only baseline?
- SOTA comparison: cloud models (synthetic cases leave the machine) or local only?
- `git init` now?
- Bulk data later via GLM 5.3 Flash (Fireworks). Verify its licence (reported MIT) and Fireworks terms on training with outputs before use.

## Working style
- My global CLAUDE.md rules apply: short answers, workflow language, ASD-STE100, ask only when a choice is hard to undo. Every question has 1–2 sentences, one small ASCII diagram, options with trade-offs, and ends with "Your call:".
- Do not install tools yourself.
- Check facts on the web before relying on them. Count things from the files, not from memory (last session a count was wrong by one).
- Update `docs/` when a decision changes or a new one is made (next free number: D43).
