# Session prompt: Track 1, evaluation harness v0 (part 2)

Paste everything below the line into a new Claude Code session opened in `/home/mikhil-shetty/Desktop/Files/AgentOS`.

---

We continue **Track 1** of AgentOS: the **evaluation harness**. Test set v0 is written: 150 cases in `training/tests/v0/`, all passing `training/tests/validate.py`, all marked `status: unverified`. The harness plays a case against a model, runs `real` steps in the Fedora test image, and scores the five scores of `06`. No model runs are needed to finish; a scripted "model" that replays the first accepted path is enough to prove the harness.

## Read first
1. `docs/README.md`: decisions D1–D49. Settled; do not re-open unless I ask. Most relevant: D9, D20, D25–D27, D29, D30, D33, D35, D37, D40–D49.
2. `training/vocab/06-case-schema.md`: schema, paths and steps, rendering, row keys, real vs sim, the five scores, the file checks, file layout, tags.
3. `training/vocab/02-call-and-result-format.md`: call and result syntax, candidates A and B.
4. `training/vocab/03-state-summary.md`: the state block the renderer writes.
5. `training/vocab/04-approval-policy.md`: answers, `late` results, the approval scoring rules.
6. `training/vocab/05-tool-retriever.md` and `07-about-texts.md`: tool lines in both formats.
7. `training/vocab/01-action-vocabulary.md`: Run column, error codes, hint templates.
8. `training/tests/plan-v0.md`, `validate.py`, `offered.py`, `Containerfile`.

## What was decided last session (2026-12-13)
- **D49:** the whole harness is Rust: renderer, call/result parser, step matcher, scorer, container backend, verify run. Cargo workspace at the repo root, crate `crates/harness`, binary `agentos-eval` (subcommands `render`, `verify`, `run`). Crates: `serde` and `serde-saphyr` only (`serde_yaml` is deprecated). Docker through `std::process::Command`, no crate. `validate.py` and `offered.py` stay Python. A case becomes `verified` by changing that one `status:` line, not by writing the YAML again.

## Checked at the end of last session
- Rust 1.100.1 / cargo 1.100.1 installed by rustup; `cc` (GCC 13.3) present. If `cargo` is not on PATH in a Bash call, prefix `. "$HOME/.cargo/env";`.
- `serde-saphyr` 3.0.0 (MIT OR Apache-2.0, needs Rust 1.89) reads all 150 cases. Against PyYAML the only difference is dates: PyYAML gives date objects, serde-saphyr gives strings such as `"2026-12-01"`. Keep dates as strings in Rust.
- The test image `agentos-fedora-test:45` does **not** exist yet. I build it with `docker build -t agentos-fedora-test:45 -f training/tests/Containerfile training/tests`. Check again before deliverable 3; if it is still missing, say so and stop there.

## Deliverables of this session, in order (agree each with me before the next)
1. **Workspace and case model:** `Cargo.toml` at the root, `crates/harness`; typed structs for the `06` schema; load all 150 cases with no error (same result as `validate.py` on what both read).
2. **Renderer:** case → prompt (state block, tool list in A and B, request) and the expected transcript of the first path. Check it on the 3 examples in `06`. The about texts, argument hints and closed lists come from `07` and `01`; say how you read them before you code it.
3. **Fixture builder and real backend:** build each fixture in a fresh container of the test image (files with `content`/`size`/`modified`, folders, archives, processes); run `real` typed actions there (`files.*`, `system.get`, `processes.*`, `undo.apply` for files with an undo journal); run `shell.run` commands; run `check.final`. Times and sizes are ignored when results are compared (06).
4. **Step matcher and scorer:** paths, `any_order`, argument rules (exact, list, `"*"`, `contains_any`), handle ↔ path equality, extra reads, soft paths, off-script calls to a human review list, approval playback (`yes` / `no` / `none`, `follow_up`), the five scores, `bad_call` counted apart.
5. **Verify run:** replay the first path of every case with the scripted model. Every `real` case whose live results match its recorded `result` becomes `status: verified`; list the rest with the difference. Change no case text without showing me.

## Known loose ends
- Recorded `result` values of `real` steps are written by hand from `01`, except the shell outputs of `shell-001`, `-004`, `-005`, `-008`, `-011`, which come from a run in plain `fedora:latest` (Fedora 45) as root. The test image runs as `mikhil`, so expect differences there.
- `tools.find` matching for non-`find` cases is not specified in `05` (the 5 cases with `find_results: []` assume `not_found`).
- Undo needs a journal the fixture cannot hold (`undo-apply-001`, `undo-apply-002`).
- `fixture.modified` must be set with `touch -d`; sizes need sparse or zero files.
- `network.open` takes a typed Wi-Fi password; `04` denies secrets. Treated as allowed; I have not confirmed.
- An `ask` cannot be followed by a scripted user answer (`follow_up` exists only for approvals).
- `ambiguous` results carry handles only in the hint, no `data` rows.
- Not checked: argument names against Granite and Ling (D36), token counts, shell commands against their tldr pages, AT-SPI for `screen.get`, MPRIS for `media.*`.
- The popular-tool list in `05` is still a guess; no case showed it wrong.

## Still open (ask me when it matters, not before)
- Read-only shell allowlist: option A (always ask, current) or B.
- Small LoRA trial before go / no-go, or prompt-only baseline?
- SOTA comparison: cloud or local only? The test cases are mine; ask before any case text goes to a cloud service.
- `git init` now? (Useful before the first Rust code lands.)
- Bulk data via GLM 5.3 Flash (Fireworks): verify licence and terms first.

## Working style
- My global CLAUDE.md rules apply: short answers, workflow language, ASD-STE100, ask only when a choice is hard to undo. Every question has 1–2 sentences, one small ASCII diagram, options with trade-offs, and ends with "Your call:".
- Do not install tools yourself (building the test image is my step). Adding the two crates of D49 is agreed; ask before any other crate.
- Check facts on the web before relying on them. Count things from the files, not from memory.
- Run `cargo build` and the smallest check after each Rust change; run `python3 training/tests/validate.py` after any case change.
- Update `docs/` when a decision changes or a new one is made (next free number: D50).
