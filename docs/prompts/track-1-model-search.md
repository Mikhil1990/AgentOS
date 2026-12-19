# Session prompt: Track 1, search for a second candidate model

Paste everything below the line into a new Claude Code session opened in `/home/mikhil-shetty/Desktop/Files/AgentOS`.

---

We continue **Track 1** of AgentOS. The baseline is done. **Granite 4.0-H-Tiny stays a candidate and is the lead.** **Ling-mini-2.0 is weaker** on tool calls and safety, so I want a better second model. This session searches for one, tests the best ones with the same harness, and proposes which model replaces Ling. No fine-tuning in this session.

What the model needs: **general text understanding, maths, and tool calls**. Tool calls matter most.

## Read first
1. `docs/README.md`: decisions D1–D54. Settled; do not re-open unless I ask. Most relevant: D5, D6, D7, D8, D9, D10, D22, D28, D29, D32, D36, D40, D54. Open question 1 (base model and licence).
2. `docs/04-local-model-strategy.md`: earlier candidates and why they were dropped.
3. `training/baseline-2026-12-14/report.md`: all baseline results, the native run (D54), and the tool-call and answer review.
4. `training/vocab/02-call-and-result-format.md`: "System text" and "Native reference run".
5. The harness adapter: `crates/harness/src/server.rs`, and `render.rs` (`system_text`, `SYSTEM_TEXT_NATIVE`, `tool_schema`).

## Hard rules for a candidate (from the decisions)
- **MoE** (D7), laptop size: about **8–16B total, 0.8–2.5B active** (D8). Say so if a model just outside this range is clearly better, but do not pick it without asking me.
- **Licence Apache 2.0 or MIT only**, and nothing that forces base naming or "Built with X" (D22). Read the licence file itself, not only the model card tag. Excluded so far: LFM2.5 (revenue cap), MobileMoE (non-commercial), Llama, Gemma, and Qwen versions with naming terms.
- **General assistant**, not a narrow specialist (D32: ZAYA1 was dropped as a math/code reasoning model). Thinking modes are allowed if they can be turned off.
- **Upstream llama.cpp** runs it, with experts in RAM (`--n-cpu-moe`), shared layers on the 16 GB GPU, 32 GB RAM (D5, D6, D10). A fork-only model does not count.
- A **native tool-calling chat template** (a tool role, documented call syntax). A **base checkpoint** is a plus for the full fine-tune (D9).
- English is enough (D28).

## What we learned (use it)
- **Format matters more than anything in a prompt-only test.** In our own call format, Granite passed 9 of 148 cases and Ling 1. With native tool calls (D54), Granite passed 59 and Ling 48. Compare candidates on the **native run** first, then on format B.
- **Final answers come as plain text, not as a `reply` call.** 56 of Granite's 59 native passes use the text-as-`reply` rule. Report this count for every candidate.
- **The bad habits that matter for us:** several tool calls in one turn (Ling: 87 turns), the same call three times in a row (Granite: 56 cases), calls to forbidden tools (Granite 11, Ling 22), changes outside every accepted path, false facts in answers, markdown in answers. `scripts/toolq.py` and `scripts/answerq.py` measure these.
- **Model cards overstate.** Check benchmark claims from a second source where one exists. Prefer tool-calling benchmarks (BFCL v4, τ²-bench or similar), instruction following (IFEval, IFBench), general knowledge (MMLU-Pro), maths (GSM8K, MATH, AIME). Say which numbers are vendor-reported.
- **GGUF traps:** the official Ling GGUF was made with a fork before the upstream merge. Check that a GGUF was made with an upstream llama.cpp build after support was merged. Check that the chat template inside the GGUF equals the one on Hugging Face (`/props` against the repo's template).
- **Setup that works:** llama.cpp **b13171** in `~/llama.cpp/llama-b13171`, CUDA 12.8 build with its own runtime copy in `~/llama.cpp/cudart-llama-b13171-bin-ubuntu-cuda-12.8-x64` (`LD_LIBRARY_PATH` set to both). Driver 595.99 supports CUDA up to 13.2: **do not change any CUDA or driver version.** The LM Studio copies of llama.cpp are not upstream; do not use them. Models in `~/models`, **Q8_0**. Server: `llama-server -m <gguf> --jinja -ngl 99 --n-cpu-moe 99 -c 16384 --port 8080`.
- **Sampling:** all baseline runs are greedy (temperature 0, seed 1). Note each candidate's recommended sampling, but keep greedy so the runs compare.
- **Cost:** one run of 148 cases takes about 15–20 minutes. `training/baseline-2026-12-14/scripts/baseline.sh` and `native.sh` run them; copy and change the model list, do not edit the dated baseline.

## Thinking Machines
Look at **Thinking Machines Lab**: which models they have released, their licences, sizes, MoE or not, llama.cpp support, and tool calling. Also check whether their tools for fine-tuning (for example Tinker) matter for our later LoRA or full fine-tune. Report facts with sources; do not guess.

## Deliverables, in order (agree each with me before the next)
1. **Search and shortlist.** Search the web for MoE models released up to now that fit the hard rules, including Thinking Machines. Give one table: name, maker, total / active parameters, licence (file checked: yes/no), naming terms, llama.cpp support (PR or release), GGUF source, native tool template, base checkpoint, benchmark numbers for tool calls, instruction following, MMLU-Pro and maths (with source). Pick at most 3 to test, and say why. Include models that fail one rule only if I should know about them.
2. **Downloads.** Give me the exact `hf download` commands for the Q8_0 GGUFs (I may ask you to run them). Check each one loads in llama.cpp b13171 with the experts in RAM, check the template, and note the GPU memory.
3. **Runs.** For each candidate: the native run (`--format b --model native:URL`) on the 148 usable cases, then format B. Same cases and settings as the baseline. Measure tokens per prompt with `/tokenize`.
4. **Comparison.** One table against Granite and Ling: the five scores, all five, `bad_call`, plus the tool-call and answer review (toolq / answerq numbers, and answers read by hand). Paired per-case comparison against Granite (as in the review). Save a dated report under `training/` and commit it.
5. **Recommendation.** Which model replaces Ling as the second candidate, or "none is better". If D32 changes, update `docs/README.md` (next free decision number: **D55**) and `docs/04-local-model-strategy.md`.

## Still open (ask me when it matters, not before)
- Go / no-go threshold.
- Small LoRA trial before go / no-go (my lean: one short trial on the two final candidates).
- SOTA comparison: cloud or local only? Ask before any case text goes to a cloud service.

## Working style
- My global CLAUDE.md rules apply: short answers, workflow language, ASD-STE100, ask only when a choice is hard to undo. Every question has 1–2 sentences, one small ASCII diagram, options with trade-offs, and ends with "Your call:".
- Check facts on the web before relying on them; give sources. Count things from the files, not from memory.
- Downloads and installs are my steps unless I ask you; give the exact command. Never change CUDA or driver versions. Ask before any new crate.
- Run `cargo build` and the smallest check after any Rust change.
- Update `docs/` when a decision changes (next free number: D55).
