# Session prompt: Inkling-2-Mini architecture review and LoRA best practice (research only)

Paste everything below the line into a new Claude Code session opened in `/home/mikhil-shetty/Desktop/Files/AgentOS`.

---

We are on **Track 1** of AgentOS. The first LoRA on **Inkling-2-Mini** fixes many cases but breaks others. Before any new training, I want to understand the model and how LoRA should be applied to it.

**This session is research only.** No training, no RunPod pod, no paid step, no change to code or training data. Ask me before you do any of these.

## Read first
1. `docs/README.md` (decisions; D56 base model, D57 data strategy, D58 data set).
2. `docs/prompts/track-1-lora-train.md` and `track-1-lora-train-2.md` (plan, eval gate, facts already checked).
3. `training/lora-2026-12-20/scripts/train.py` (what was trained).
4. `docs/prompts/inkling-2-mini-architecture.png` (architecture diagram; open it).

## The architecture, from the diagram (check each point against the source code)
- 24 distinct layers, 48 layer visits per token. Layers 0-5, then a 12-layer core (6-17) that runs 3 times with the same weights, then layers 18-23.
- Passes 2 and 3 start from the saved state of layers 0-5. Each core layer reads two residual blocks from the previous pass through depth-wise attention (four learned queries per layer), and gets separate gated messages into Q, K, V and the MoE input.
- Each visit has its own KV and convolution state.
- Each residual block has 5 sliding-window layers (1,024 tokens) and 1 full causal attention layer, which uses dynamic K/V convolutions.
- Each layer has 128 routed SwiGLU experts, 8 used per token, sigmoid router, weights scaled by 8.

## What we trained
- LoRA on attention only: `q_proj.linear`, `k_proj.linear`, `v_proj.linear`, `o_proj.linear`, `o_proj.gate_proj`, all 24 layers (240 tensors, 8.7M parameters). No experts, no message gates, no router.
- Rank 16, **alpha 32** (strength 2x), learning rate 1e-4, 2 epochs, effective batch 16, 364 steps.
- Unsloth 2026.12.13, packed load of the served GGUF (`UD-Q4_K_M`), `transformers` 5.24.0. About 6.7 h on an A40.
- Held-out loss: 1.09 before, 0.157 after.
- Unsloth's Inkling guide (read 2026-12-20): LoRA on attention **and** routed experts (`finetune_mlp_modules=True`), r=8, alpha=8, lr 2e-4. It drops experts only when memory is short. It gives no quality comparison. The model card gives no LoRA advice.

## Eval results (native run; partial, stopped on purpose)
Cases the base model failed (all 134 run): **82 now pass** (v2 14 of 18, v1 34 of 56, v0 34 of 60).

Cases the base model passed (small set covering every action; v0 not finished): v2 14 pass, 3 broke; v1 27 pass, 10 broke; v0 4 pass, 3 broke.

The same 13 broken cases (`training/lora-2026-12-20/broken.txt`):

| Setup | Result |
|---|---|
| No adapter | 9 of 9 checked pass, so the test program change is probably not the cause |
| Full adapter | 0 of 13 pass |
| Adapter without layers 6-17 | 6 of 13 pass |

12 cases the adapter had fixed (`fixed.txt`): without layers 6-17 only 5 still pass. So removing those layers gives no net gain. Half strength was **not** run.

Main failure pattern in 12 broken cases read by hand: the model acts before it looks up the target (6), suggests or asks instead of doing (3), gives up after one poor search (2), argument in the wrong form (1).

Raw outputs: `training/lora-2026-12-20/raw/` and `raw-layers/`. Model thinking for some cases (no adapter, full, without 6-17): `training/lora-2026-12-20/raw-think/`, if present.

## Key finding (read this first, 2026-12-21)
The base model writes short thinking before many calls, even with `reasoning_effort: none`. **The adapter removes it.** The training set has no thinking text in any assistant turn, so the loss taught the model to go straight to the call. This probably explains "acts before it looks". It is not yet proven: it is from 6 cases. Files: `training/lora-2026-12-20/raw-think/` (`base`, `full`, `no617`).

Cheap tests to plan first (no training): run the broken cases with the adapter and a higher `reasoning_effort`; see if thinking and correct behaviour return. For the next training set, compare: (a) thinking text in the examples, (b) no loss on the tokens that choose between thinking and calling.

## Questions to answer
1. How does one forward pass work? Read the `inkling2_loop` modeling code in `transformers` 5.24.0 (GitHub source is fine) and llama.cpp b13171 (`src/models/`, `conversion/inkling2.py`). Say where the diagram and the code differ.
2. How does a LoRA on a shared core layer act over 3 passes? Do the gradients of all 3 passes add up in training? Does llama.cpp apply the adapter in all 3 passes, the same way as Unsloth? How can we test that the two give the same output (for example logits or perplexity on a fixed set)?
3. Which modules should get LoRA: attention, experts, message gates, router? Note: the converter reorders expert `w13` rows (part-2 prompt), so check expert LoRA conversion before you recommend it.
4. What does the web say about LoRA on looped, weight-shared (recursive) transformers and on MoE: rank, alpha, learning rate, which layers, over-training signs? Give links, and mark each claim as primary source, secondary source, or your inference.
5. Is the failure pattern more likely the layer choice, the strength, or the training data? Check `training/data-gen-2026-12-19/kept-all.jsonl`: how often does an example look up a target before it acts, against acting at once?

## Deliverable
`docs/04b-inkling-lora-review.md`: verdict first; one diagram of where the adapter sits in the 3 passes; a recommended setup for the next run with its reason and cost estimate; the cheap local tests to run before paying for training; and a "Not checked" list. Then ask me before any training.

## Rules
- Simple English, short answers, workflow words. Say what you did not check.
- RunPod: read `docs/runpod.md`. The repo is public: never write a key into a tracked file.
