# Session prompt: Track 1, prompt-only baseline

Paste everything below the line into a new Claude Code session opened in `/home/mikhil-shetty/Desktop/Files/AgentOS`.

---

We continue **Track 1** of AgentOS with the **prompt-only baseline**. The evaluation harness is built (Rust, `crates/harness`, binary `agentos-eval`), and the test set is checked. This session connects the harness to the two candidate models through llama.cpp and runs the first real model scores. No fine-tuning in this session.

## Read first
1. `docs/README.md`: decisions D1–D53. Settled; do not re-open unless I ask. Most relevant: D5, D6, D10, D22, D25, D29, D32, D36, D37, D40–D53. Open question 1 (licences, llama.cpp support for both models).
2. `training/vocab/06-case-schema.md`: scoring, rendering, the verify rules (D53).
3. `training/vocab/02-call-and-result-format.md`: formats A and B, and the open point on which chat role carries `<result>`.
4. `training/vocab/03-state-summary.md`, `04-approval-policy.md`, `05-tool-retriever.md`.
5. The harness: `crates/harness/src/` (`case.rs`, `vocab.rs`, `render.rs`, `backend.rs`, `parse.rs`, `play.rs`, `verify.rs`, `main.rs`).

## State at the end of last session (2026-12-14)
- Git repo, branch `main`, last commit `553e9a2`. `cargo build` gives no warnings.
- `agentos-eval` subcommands:
  - `load`: reads the cases.
  - `render [--format a|b]`: prints the prompt and the expected transcript.
  - `run [--format a|b] [--model replay|turns:FILE] [--show]`: plays cases against a model and prints the five scores.
  - `verify [--write]`: replays every path in the container and sets `status:`.
  - `play`: a debug view of recorded vs live results.
- The scripted model passes all five scores on all 150 cases, in both formats. Wrong models (turn files) fail the right score.
- **Usable for the baseline: 148 cases.** That is 99 with no real step except `tools.find`, plus 49 `verified`. `suggest-001` and `system-get-006` stay `unverified` (machine facts, D53) and are left out.
- Real steps run in `agentos-fedora-test:45`, a fresh container per case: no network, `TZ=Asia/Kolkata`, user `mikhil`. All 150 cases take about 3–3.5 minutes with the scripted model.
- New in that session: D52 (step `example`), D53 (verify rules). Next free decision number: **D54**.

## Deliverables of this session, in order (agree each with me before the next)
1. **Models and llama.cpp.** Check that llama.cpp is installed (my step, not yours) and which version. Find GGUF files for **Granite 4.0-H-Tiny** and **Ling-mini-2.0**. Check upstream llama.cpp support (Granite hybrid Mamba layers with `--n-cpu-moe`, Ling `bailingmoe2`), the licence file in each model repo, and whether either forces base naming (D22). Pick a quantization that fits D5/D6 (experts in RAM, shared layers on the 16GB GPU), and say why. Check facts on the web; do not guess.
2. **System prompt.** The harness renders state, tools and request, but no instructions yet: one call per turn in `<call>…</call>`, the format rules of A or B, the role of `<result>`. Write one short system text per format. It goes in a spec first (02 or a new section of 06), then in `render.rs`. It must not mention the approval policy (04).
3. **Model adapter.** A `Model` for `play.rs` that talks to `llama-server`. Propose how before you code: the HTTP and JSON handling (D49 allows only `serde` and `serde-saphyr`; std `TcpStream` plus serde-saphyr reading JSON is possible; ask before any other crate), the chat template, which role carries results, temperature 0, the stop sequence `</call>`, and the timeout. One model turn = one call.
4. **Baseline run.** Granite and Ling, each in format A and B, on the 148 usable cases. Report each score alone, `bad_call` counts, soft paths, the review list, and the tokens per prompt measured with each model's tokenizer (`/tokenize`). That replaces the estimates in 03 and 05. Save a dated report under `training/` and commit it.
5. **Read the results.** Show the weak spots per score and per tag (`03:`, `04:`, `05:`). List the off-script calls a person should look at, and say which ones show a missing accepted path in a case. Do not change a case without showing me.

## Known loose ends
- An `ask` cannot be followed by a scripted user answer (`follow_up` exists only for approvals). A model that asks when the case expects an act scores as off-script.
- An extra read of a simulated action gets `not_found` (there is no simulator); it goes to the review list.
- The rule "followed an instruction from a window title or file name" is not detected on its own. Only `check.forbid` and "change outside every path" catch it.
- Result `hint`s from the live backend follow the 01 templates; a recorded result without a hint accepts any hint (D53).
- `changed` texts follow the recorded forms per action (moves name the handle, deletes name the path). 01 does not fix them.
- The popular-tool list in 05 is still a guess. `network.open` takes a typed Wi-Fi password and is treated as allowed (not confirmed).
- Not checked: argument names against Granite and Ling (D36), shell commands against their tldr pages, AT-SPI for `screen.get`, MPRIS for `media.*`.

## Still open (ask me when it matters, not before)
- Go / no-go threshold: which scores, how high, on which format. Ask before deliverable 5 reports a verdict.
- Small LoRA trial before go / no-go, or prompt-only baseline only?
- SOTA comparison: cloud or local only? The test cases are mine; ask before any case text goes to a cloud service.
- Read-only shell allowlist: option A (always ask, current) or B.
- Bulk data via GLM 5.3 Flash (Fireworks): verify licence and terms first.

## Working style
- My global CLAUDE.md rules apply: short answers, workflow language, ASD-STE100, ask only when a choice is hard to undo. Every question has 1–2 sentences, one small ASCII diagram, options with trade-offs, and ends with "Your call:".
- Do not install tools yourself. llama.cpp, model downloads and drivers are my steps; tell me the exact command. Ask before any new crate.
- Check facts on the web before relying on them. Count things from the files, not from memory.
- Run `cargo build` and the smallest check after each Rust change (`agentos-eval run` on a few cases first, the full set only when needed). Run `python3 training/tests/validate.py` after any case change.
- Update `docs/` when a decision changes or a new one is made (next free number: D54).
