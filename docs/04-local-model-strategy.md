# 04 — Local Model Strategy

Model names, sizes, licences and benchmark numbers come from the ChatGPT session. **Verify each one on its model card before you use it.**

## 1. Goal

A small, always-resident local model that is very good at a narrow job:
1. Understand what the user wants from the OS.
2. Find the right app, window, file, setting or resource.
3. Pick the right OS action or tool.
4. Emit structured, predictable commands.
5. Check that the action worked.
6. Know when it cannot act safely.

Optimise for **the smallest model that reliably produces valid, verifiable OS actions** — not the smallest model that can chat.

Core research bet: can a specialised small model operate a computer more reliably than a general 30B model that uses screenshots?

## 2. How the requirement changed

```
Dense 3B–8B  ->  Dense 0.5B–2B  ->  Mobile MoE (1.3–5.3B total)  ->  Laptop MoE (8–16B total)
 (first idea)    (min footprint)     ("we must use MoE")             ("laptop, not mobile")
```

**Current target**

| Property | Target |
|---|---|
| Architecture | Sparse MoE, fine-grained experts preferred |
| Total parameters | 8B–16B |
| Active parameters | 0.8B–2.5B per token |
| Inference weights | 4-bit or 5-bit |
| Memory budget on target laptops | 8–16GB RAM/VRAM |
| Cloud | Not needed for routine work |
| Training | Full-parameter fine-tune of the chosen base model |

**Decided in review (README D5, D6, D9, D10):**
- Placement: **experts on CPU / system RAM, shared always-active layers on GPU.** Discrete NVIDIA is the main design. Future unified-memory laptops use the same split; there, expert speed depends on shared RAM bandwidth just like on the dev host.
- Reference hardware: 32GB RAM + 16GB GPU. An 8GB-GPU profile comes later.
- Engine: llama.cpp embedded in a Rust service (it already supports the expert-on-CPU split, keeping GPU VRAM around ~3–4 GB per D80).
- Training code may be Python (offline only). Nothing Python ships in the OS.
- Finalized local models: **Inkling-2-Mini** and **Qwen4-35B-A3B** (see §3 below). The app is model-agnostic and loads whichever model, adapter, and settings are configured.

Caution: **do not pick a model by active parameter count alone.** All expert weights must still be stored and read. Laptop speed can be limited by memory bandwidth. A study of MoE on consumer hardware found sparse activation does not automatically make MoE faster than dense models.

## 3. Finalized local models & candidate history

### Finalized local models

AgentOS is **model-agnostic** — the model path, optional adapter, and runtime settings are read from configuration so the app never hardcodes a single model. We have finalized on two local-first sparse MoE models, both run with experts offloaded to system RAM and always-active layers on GPU (~3–4 GB VRAM, D80):

| Model | Total / active | Why it was chosen | Measured results |
|---|---|---|---|
| **Inkling-2-Mini** (Thinking Machines) | 26.4B total (26.07B in GGUF) / ~3.1B unique weights per token (~5.4B compute with middle-layer loops); 128 experts, top-8 | Primary fine-tuned base (D56). Apache 2.0 by its model card; multimodal (image support for later). Strong structured tool-call discipline (never emits multiple calls per turn, writes clean `reply` calls). | Base: **221/356** across v0/v1/v2 (88/148 OS, 42/60 app). **LoRA v2 (D59):** **267/358** (+45 passes), `shell.run`-first cut 36 → 15. |
| **Qwen4-35B-A3B** | 35B total / 3B active per token | Finalized high-speed local model option. Strong untuned baseline and significantly faster generation on CPU-offloaded experts at comparable GPU memory. | 12-case CPU-offload comparison (2026-12-24): **7/12 untuned** (vs 5/12 untuned Inkling-2-Mini, 10/12 LoRA Inkling-2-Mini) at **40.7 tok/s** vs **14.5 tok/s** (~2.8× faster) at similar GPU VRAM. |

> Both models are larger than the early 8–16B total parameter target in §2 (item 8), by explicit choice: with experts in system RAM on a 32 GB laptop, they stay under ~3–4 GB GPU VRAM while delivering substantially better real-world action accuracy.

### Earlier candidate history (superseded)

**Superseded by D56 (2026-12-19):** **Granite 4.0-H-Tiny** (7B / 1B active, Apache 2.0) and **Ling-mini-2.0** (16B / 1.4B active, MIT) were tested in the Track 1 baseline (D32) and replaced by Inkling-2-Mini. ZAYA1-8B was dropped earlier (math/code reasoning focus). SOTA models are used for comparison only. The tables below are the original ChatGPT-session list, kept for history.

### Primary (laptop target)

| Model | Total / active | Notes | Licence (reported) |
|---|---|---|---|
| **ZAYA1-8B** (Zyphra) | 8.4B / 0.76B | MLP-based expert router, Compressed Convolutional Attention, strong reasoning/coding, base lineage available | Apache 2.0 |
| **LFM2.5-8B-A1B** (Liquid AI) | 8.3B / 1.5B | 32 experts, top-4; 24 layers; hybrid conv + attention + MoE; 128K context; Base checkpoint; built for personal assistants, tool chaining; GGUF/ONNX/MLX | LFM Open License — US$10M annual revenue limit for commercial use |

These two are the serious candidates. LFM2.5 is the closest fit to assistant behaviour; ZAYA1 has the lowest active count and the cleanest licence.

### Baselines / research

| Model | Total / active | Notes |
|---|---|---|
| MobileMoE-L (Meta) | 5.3B / 0.92B | 60 experts, top-4; Base/SFT/QAT. Non-commercial research licence. Baseline only. |
| MobileMoE-M | 2.8B / 0.53B | INT4 ~1.48 GB |
| MobileMoE-S | 1.3B / 0.27B | INT4 ~0.68 GB |

### Earlier dense candidates (kept for reference)

LFM2.5-1.2B (on-device, Base checkpoint, tool calling), Qwen3.5-0.8B / 2B (thinking modes, MCP tool use), MiniCPM5-2B (~2.5B, 131K context, agent/tool use), SmolLM3-3B (fully open training recipe — useful to study).

## 4. Research worth reading

| Work | Why it matters |
|---|---|
| Sub-2B tool-calling study (2026) | Qwen2.5-1.5B hit 75–79% on tool calls, but raw valid JSON was poor. → Fine-tune for tool *selection*, enforce the schema *outside* the model (constrained decoding). |
| AgentCPM-GUI | GUI agents need grounding-aware training, trajectories, RL fine-tuning (8B model). GUI control is a different problem from OS control. |
| Jedi / OSWorld-G | Separate GUI grounding model (3B) + separate planner works well → keep perception separate. |
| CoSMoEs | Compact sparse MoE for on-device: decomposed expert weights, better offloading, lower latency. |
| FloE | Expert compression + prediction to cut CPU→GPU expert loading; up to 9.3x expert compression on Mixtral-8x7B. |
| fMoE | Fine-grained expert caching, prefetch, offloading from routing patterns. |
| OSWorld | 369 reproducible computer tasks on real apps — end-to-end evaluation. |

## 5. Split of responsibilities

Do not make one model do everything. Do not give the LLM work that deterministic services do better.

| Role | Size (dense-era guide) | Start with |
|---|---|---|
| A. Intent and context interpreter | small | Merge A+B into the one fine-tuned MoE |
| B. OS action planner | small–medium | (same model) |
| C. Attention / relevance ranking | 100M–500M or non-LLM | Rules and scoring first |
| D. GUI perception (screenshots) | optional specialist | Only when APIs/accessibility are missing; do not keep loaded |
| Embeddings | separate light model | For search / context retrieval |

## 6. AmbientMoE — expert specialisation idea

```
User request + OS context (intent, active app/window, permissions)
        |
Shared backbone + sparse router
        |
 Experts (conceptual): intent | OS control | file & app | context | workflow | safety
        |
Structured OS action plan (typed ops, args, approval flags)
        |
Deterministic execution + verification
```

- Do **not** hard-code one expert per category. Let the router learn. Encourage specialisation through data design, routing objectives and load balancing.
- Measure: expert utilisation, routing entropy, expert overlap, performance per task category.
- Possible moat: trained routing around app interaction, file/info retrieval, system config, context/memory retrieval, workflow execution, safety/verification.
- Pair with expert-level quantisation and CPU/GPU expert placement.

## 7. Training data: an OS Action Language

**Model–OS contract (decided, README D23–D29).** The dataset is written against this contract; changing it means regenerating data and retraining.

```
Request ─► OS retrieves 10–20 relevant tools (D25) + compact state summary ~300–800 tokens (D26)
        ─► model emits a call in OUR fixed format (D29)
             ├─ typed action (preferred)
             └─ shell.run(command, reason) when no typed action fits (D23)
        ─► OS policy decides approval (D24) ─► run (shell: sandbox + snapshot first)
        ─► one fixed result: ok / error code / changed state / undo id (+ optional hint, D35) (D27) ─► model verifies or recovers
```

- Language: English only for v1 (D28).
- Shell: train broadly on shell for **this OS** (Fedora, bootc, Flatpak, toolbox, systemd, COSMIC). No apt/Ubuntu habits. The model must say in plain words what each command does and prefer a typed action when one exists.
- Retriever misses: include cases where the right tool is not in the list → use another tool, fall back to shell, or ask.
- Approval: include "approval required" and "denied" results; the model explains and waits, never retries around a denial.

The earlier dense-era note below ("do not train generic OS knowledge") is narrowed: no generic OS *documentation*, but broad *shell usage* for this OS is in scope (D23). Typed vocabulary starts small and grows with OS development.

| Category | Operations |
|---|---|
| Windows | focus, minimise, maximise, switch |
| Files | search, open, move, rename |
| Applications | launch, close, inspect |
| System | network, Bluetooth, volume, power |
| Context | get previous activity, find related work |
| Attention | rank, explain, notify, defer |
| Automation | run workflow, verify, request approval |

Example record:

```json
{
  "context": {"active_app": "file_manager", "selected_file": null},
  "user": "Open the latest invoice I downloaded",
  "expected": {
    "intent": "find_and_open_file",
    "entities": {"document_type": "invoice", "location": "downloads", "sort": "modified_desc"},
    "actions": [
      {"tool": "filesystem.search", "args": {"directory": "~/Downloads", "type": "invoice", "sort": "modified_desc"}},
      {"tool": "filesystem.open", "args": {"selection": "first_result"}}
    ],
    "approval": false
  }
}
```

Dataset must include:
- many phrasings of the same intent,
- ambiguous requests where the model must ask,
- missing or wrong resources,
- multi-step operations,
- failed actions and recovery,
- permission-denied cases,
- **cases where it should do nothing**,
- **cases where it should recommend, not execute**.

Behaviour the model must learn:

| Request | Correct behaviour |
|---|---|
| "Find my recent invoice." | Search |
| "Open my recent invoice." | Search and open |
| "Clean up my downloads." | Ask what to delete, or propose a review |
| "Delete all temporary files." | Check scope and permissions first |

Training objectives: intent understanding, context interpretation (resolve references from current state), tool selection, action planning, error recovery, autonomy control (suggestion vs request vs approval), verification.

Use a larger teacher model to generate first trajectories (distillation), then collect real execution feedback.

## 8. Training stages

| Stage | Method | Purpose |
|---|---|---|
| 1 | Supervised fine-tuning (SFT) | Learn the OS action language |
| 2 | Negative examples | Learn when not to act |
| 3 | DPO | Prefer correct, short, safe plans |
| 4 | Execution feedback | Learn from real success/failure |
| 5 | GRPO (optional) | Better multi-step decisions |

Execution-feedback reward signals: did the right window open, was the right file picked, did the state change as expected, did it ask permission when required, did it recover from errors.

Other optimisation ideas: constrained decoding to valid schemas, compact state representation instead of dumping system info into context, speculative next-action prediction checked by deterministic validators.

## 9. Full fine-tuning on the RTX 5060 Ti 16GB (dev machine, 32GB RAM)

Full fine-tune updates all weights, including experts not picked in a batch. MoE cuts compute per token but **not optimizer-state memory**.

Rough BF16 full fine-tune memory (weights + grads + master weights + Adam, before activations):

| Total params | Training memory |
|---:|---:|
| 1.3B | 20–26 GB |
| 2.8B | 45–55 GB |
| 5.3B | 85–105 GB |
| 8.3B | 130–160 GB |

So an 8B MoE full fine-tune does **not** fit in 16GB VRAM by normal means. Ways to still do full-parameter updates locally (slow):
- CPU optimizer-state offloading,
- CPU/NVMe parameter offloading,
- gradient checkpointing,
- micro-batch size 1,
- BF16,
- memory-efficient optimizers and kernels.

With the 26.4B base of D56, the same table gives about 400 GB, so a local full fine-tune is not possible: LoRA / QLoRA locally, a full fine-tune only on a rented GPU. Re-plan before training.

Plan (before D56): use the 5060 Ti for architecture experiments, data generation, inference benchmarks and smaller full fine-tunes. For the final 8B model, either accept slow offloaded training or rent a large GPU.

(Earlier dense-era note: QLoRA for fast iteration, merge adapters and quantise for shipping. Superseded by the full fine-tune decision, but still useful for quick experiments.)

## 10. Experiments

| Exp | Model | Training |
|---|---|---|
| A | **Inkling-2-Mini** (D56, D59) | LoRA v2 trained and passing eval gate (267/358); further LoRA iterations from daily-use records; full fine-tune only on a rented GPU (~400 GB, see §9) |
| B | **Qwen4-35B-A3B** | Finalized high-speed local model option; evaluated untuned (~40.7 tok/s with CPU-offloaded experts); candidate for full eval suite and LoRA tuning |
| Ref | SOTA models | No training; comparison ceiling on the same test set |

Same dataset and same evaluation environment for all.

Metrics:
1. Intent accuracy.
2. Correct tool and argument selection.
3. End-to-end task completion.
4. Unnecessary and unsafe actions.
5. Memory use and time to first token / latency.
6. Routing behaviour (MoE).

Also test with **10, 30 and 100 available tools.** A model that works with 5 tools but fails with 100 is not ready.

Evaluation sets: own OS action benchmark, OSWorld, OSWorld-G.

## 11. Rough inference memory (4-bit weights only)

KV cache, context, runtime and app memory come on top.

| Model size | 4-bit weights |
|---|---:|
| 0.8B | 0.4–0.6 GB |
| 1.2B | 0.6–0.9 GB |
| 2.5B | 1.3–1.7 GB |
| 3B | 1.6–2.0 GB |
| ~8B MoE | ~4–5 GB (estimate; all experts stored) |

## 12. Data volume and generation cost (estimate, 2026-12-03)

Who makes what:
- **Claude Code sessions:** vocabulary spec, call format, state template, approval and retriever stubs, test set v0 (~150 hand-checked cases). Judgment work, small volume.
- **GLM 5.3 Flash via Fireworks API:** bulk training data. Every example must pass the Fedora check (D30) before it is kept. Consider a second generator model so the data does not copy one model's style.

How much data (kept examples, after the Fedora check):

| Set | Kept examples | Purpose |
|---|---:|---|
| Test set v0 | ~150 | Baseline, go / no-go. Never used for training |
| LoRA trial set | ~2,000 | Quick fine-tune check before go / no-go |
| SFT v1 | ~40,000 | Typed actions, shell, multi-step, ask, suggest, do-nothing, denied, missing tool, recovery |
| Negative / DPO pairs | ~10,000 | Prefer short, safe, correct plans |
| **Total** | **~52,000** | |

Reference: TinyAgent used ~40K examples for 16 macOS tools (1.1B model reached ~80%). We have more tools, shell and multi-turn cases, so 40K SFT is a floor, not a ceiling.

Cost (Fireworks GLM 5.3 Flash, reported price on 2026-12-01: $0.15 / 1M input, $0.03 / 1M cached input, $0.50 / 1M output; verify before use):

| Item | Assumption | Cost |
|---|---|---:|
| Generations | ~2x kept examples (Fedora check rejects ~half) → ~105K | |
| Input | ~3K tokens each (~2K cacheable) → ~315M tokens | ~$25–50 |
| Output | ~1K tokens each → ~105M tokens | ~$55 |
| Re-runs, prompt fixes, extra LLM review | x2 margin | ~$80–100 |
| **Total** | | **~$150–250** |

Not included: fine-tune compute, SOTA comparison API calls (small: ~150 cases per model), Fedora check runs (local, no cost).

Still to verify: GLM 5.3 Flash licence (reported MIT) and Fireworks terms on training with outputs; TinyAgent's real dataset size (40K vs 80K reported).

**Update 2026-12-19 (D57):** first batch is capped at $3 of the $5 key (about 1,000–1,300 kept examples), then a LoRA trial. Mix of program-built and GLM-written cases; on-policy mining and DPO pairs follow the trial. One generator for now; a second one is decided after the trial. The $150–250 estimate for the 40K set is unchanged until the pilot gives the real cost per kept example.
