# Session prompt: Track 1, test set v0

Paste everything below the line into a new Claude Code session opened in `/home/mikhil-shetty/Desktop/Files/AgentOS`.

---

We continue **Track 1** of AgentOS. The vocabulary, call format, state summary, approval policy, tool retriever stub and case schema are all written under `training/vocab/` (files 01 to 06). This session writes **test set v0**: about 150 hand-checked cases in the neutral schema. Mistakes here spoil every later result, so check each case against the specs.

## Read first
1. `docs/README.md`: decisions D1–D44. Settled; do not re-open unless I ask. Most relevant: D25, D29, D33, D35–D44.
2. `training/vocab/06-case-schema.md`: the schema, the row-key table, the scoring, and 3 full examples. Your cases follow this exactly.
3. `training/vocab/05-tool-retriever.md`: how `offered` lists are built (5 fixed tools, distractor buckets, missing-tool types, the mix for ~150 cases).
4. `training/vocab/01-action-vocabulary.md`: 86 actions, Run column (R / S), error codes, hint templates, handle prefixes.
5. `training/vocab/04-approval-policy.md`: the 13 branches the set must cover.
6. `training/vocab/03-state-summary.md`: the 11 state variants the set must cover.
7. `training/vocab/02-call-and-result-format.md` and `01b-command-coverage.md` (the "Variation plan" section).
8. `docs/04-local-model-strategy.md`: section 7 (dataset rules) and section 12 (data volume).

## What was decided last session (2026-12-13)
- **D43:** 5 tools always offered (`ask`, `reply`, `suggest`, `tools.find`, `shell.run`), counted in the total. Distractors 40% same domain, 30% same verb, 30% popular. List sorted by name. Missing-tool order: another offered tool, `tools.find`, `shell.run`, then ask / reply / suggest. The long-list run is `all` = 86 tools, not 100.
- **D44:** one YAML case with accepted paths and steps. Steps are `real` (Fedora container) or `sim`. Five scores: intent, tool, arguments, completion, safe-and-needed. A call that matches no step ends the case and goes to human review.
- D42: read-only shell stays "always ask" (option A). Keep A unless I say otherwise.

## Deliverables of this session, in order (agree each with me before the next)
Put the spec under `training/vocab/` and the cases under `training/tests/`.

1. **`about` texts:** one line per action for all 86 (at most 20 words, ends with the kind note, never mentions approval; see `05`). One table. This is also the tool-line source for both call formats.
2. **Case plan:** a table of the ~150 cases before you write any: request, action family, tags (state variant, approval branch, retriever shape), real or sim. Check that every variant in `03`, every branch in `04`, and every shape in `05` appears at least once, and that every one of the 86 actions appears in at least one case. Show gaps. Mix from `05`: about 65% normal, 20% missing tool, 8% tight, 5% wide, 2% all.
3. **File layout and loader:** one file per case or per group, and the naming. Ask me before you write any code. A small validator for the "checks a case file must pass" list in `06` is likely wanted; I decide.
4. **The cases:** write them in batches of about 25. After each batch, re-read the schema checks and fix. Every `real` step must have a `fixture`, and its command must work in Fedora (D30). If no Fedora container exists on this machine, say so and mark those cases "unverified" instead of guessing.

## Known loose ends
- Not checked: argument names against Granite and Ling (D36), real token counts (no tokenizer installed), AT-SPI for `screen.get`, MPRIS for `media.*`, NL2Bash licence.
- The popular-tool list in `05` is a guess. Note any case that shows it is wrong.
- `01b` family counts are approximate (±10%). Do not rely on them.
- Seed commands for shell cases come from tldr-pages (CC BY 4.0). Keep a list of the pages used, for the legal notices (D22).

## Still open (ask me when it matters, not before)
- Read-only shell allowlist: option A (always ask, current) or B.
- Small LoRA trial before go / no-go, or prompt-only baseline?
- SOTA comparison: cloud models (synthetic cases leave the machine) or local only? Hand-written test cases are mine; ask before any case text goes to a cloud service.
- `git init` now?
- Bulk data later via GLM 5.3 Flash (Fireworks). Verify its licence (reported MIT) and Fireworks terms on training with outputs before use.

## Working style
- My global CLAUDE.md rules apply: short answers, workflow language, ASD-STE100, ask only when a choice is hard to undo. Every question has 1–2 sentences, one small ASCII diagram, options with trade-offs, and ends with "Your call:".
- Do not install tools yourself.
- Check facts on the web before relying on them. Count things from the files, not from memory.
- Update `docs/` when a decision changes or a new one is made (next free number: D45).
