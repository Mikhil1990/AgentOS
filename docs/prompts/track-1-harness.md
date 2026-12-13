# Session prompt: Track 1, evaluation harness v0

Paste everything below the line into a new Claude Code session opened in `/home/mikhil-shetty/Desktop/Files/AgentOS`.

---

We continue **Track 1** of AgentOS. Test set v0 is written: 150 cases in `training/tests/v0/`, all passing `training/tests/validate.py`, all marked `status: unverified`. This session builds the **evaluation harness**: it plays a case against a model, runs `real` steps in the Fedora test image, and scores the five scores of `06`. No model runs yet are needed to finish; a scripted "model" that replays the first accepted path is enough to prove the harness.

## Read first
1. `docs/README.md`: decisions D1–D48. Settled; do not re-open unless I ask. Most relevant: D25–D27, D29, D30, D33, D35, D37, D40–D48.
2. `training/vocab/06-case-schema.md`: schema, paths and steps, rendering, row keys, real vs sim, the five scores, the file checks, file layout, tags.
3. `training/vocab/02-call-and-result-format.md`: call and result syntax, candidates A and B.
4. `training/vocab/03-state-summary.md`: the state block the renderer writes.
5. `training/vocab/04-approval-policy.md`: answers, `late` results, the approval scoring rules.
6. `training/vocab/05-tool-retriever.md` and `07-about-texts.md`: tool lines in both formats.
7. `training/vocab/01-action-vocabulary.md`: Run column, error codes, hint templates.
8. `training/tests/plan-v0.md` (the case plan and the changes made while writing), `validate.py`, `offered.py`, `Containerfile`.

## What was decided last session (2026-12-13)
- **D45:** one fixed `about` line per action (`07`); kind note from Kind + Undo; the renderer adds argument hints and closed lists (also the `settings.set` keys).
- **D46:** one case per file, `v0/<id>.yaml`; validator; test image `agentos-fedora-test:45` from `training/tests/Containerfile` (Fedora 45 + procps-ng, python3, diffutils, zip; user `mikhil`, passwordless sudo).
- **D47:** `files.find` keeps `query` required; `query=*` lists a folder; a literal `*` in a case is `["*"]`.
- **D48:** `intent` may be a list (5 cases).
- Smaller spec changes, all in `06`: `status` field; fixture types `folder`, `archive` (`members`), `process` (`command`); `fixture: []` for a real step that needs no files; `tools.find` needs no fixture; every file in `state.recent_files` must be in `fixture` (not the other way); `ref` holds a URL for a `page`; `retriever.right` when the builder got other task tools than the paths hold.

## Deliverables of this session, in order (agree each with me before the next)
1. **Language and layout.** Ask me first: D9 says Rust for what ships and Python for offline tools, and D20 says the harness carries over into the OS. The choice is hard to undo.
2. **Renderer:** case → prompt (state block, tool list in A and B, request) and the expected transcript of the first path. Check it on the 3 examples in `06`.
3. **Fixture builder and real backend:** build each fixture in a fresh container of the test image (files with `content`/`size`/`modified`, folders, archives, processes); run `real` typed actions there (`files.*`, `system.get`, `processes.*`, `undo.apply` for files with an undo journal); run `shell.run` commands; run `check.final`. Times and sizes are ignored when results are compared (06).
4. **Step matcher and scorer:** paths, `any_order`, argument rules (exact, list, `"*"`, `contains_any`), handle ↔ path equality, extra reads, soft paths, off-script calls to a human review list, approval playback (`yes` / `no` / `none`, `follow_up`), the five scores, `bad_call` counted apart.
5. **Verify run:** replay the first path of every case with the scripted model. Every `real` case whose live results match its recorded `result` becomes `status: verified`; list the rest with the difference. Change no case text without showing me.

## Known loose ends
- Nothing has run in the test image yet; I build it with `docker build -t agentos-fedora-test:45 -f training/tests/Containerfile training/tests`. If it does not exist, say so.
- Recorded `result` values of `real` steps are written by hand from `01`, except the shell outputs of `shell-001`, `-004`, `-005`, `-008`, `-011`, which come from a run in plain `fedora:latest` (Fedora 45) as root.
- `tools.find` matching for non-`find` cases is not specified in `05` (the 5 cases with `find_results: []` assume `not_found`).
- Undo needs a journal the fixture cannot hold (`undo-apply-001`, `undo-apply-002`).
- `fixture.modified` must be set with `touch -d`; sizes need sparse or zero files.
- `network.open` takes a typed Wi-Fi password; `04` denies secrets. Treated as allowed; I have not confirmed.
- An `ask` cannot be followed by a scripted user answer (`follow_up` exists only for approvals).
- `ambiguous` results carry handles only in the hint, no `data` rows.
- Not checked: argument names against Granite and Ling (D36), token counts, shell commands against their tldr pages, AT-SPI for `screen.get`, MPRIS for `media.*`.
- tldr pages used for shell seeds (D22, CC BY 4.0): `sha256sum`, `chmod`, `ln`, `find`, `xargs`, `wc`, `rpm`, `sort`, `du`, `rm`, `curl`, `df`, `tee`.
- The popular-tool list in `05` is still a guess; no case showed it wrong.

## Still open (ask me when it matters, not before)
- Read-only shell allowlist: option A (always ask, current) or B.
- Small LoRA trial before go / no-go, or prompt-only baseline?
- SOTA comparison: cloud or local only? The test cases are mine; ask before any case text goes to a cloud service.
- `git init` now?
- Bulk data via GLM 5.3 Flash (Fireworks): verify licence and terms first.

## Working style
- My global CLAUDE.md rules apply: short answers, workflow language, ASD-STE100, ask only when a choice is hard to undo. Every question has 1–2 sentences, one small ASCII diagram, options with trade-offs, and ends with "Your call:".
- Do not install tools yourself (building the test image is my step).
- Check facts on the web before relying on them. Count things from the files, not from memory.
- Run `python3 training/tests/validate.py` after any case change.
- Update `docs/` when a decision changes or a new one is made (next free number: D49).
