# Session prompt: Track 1, first LoRA on Inkling-2-Mini (RunPod), part 2

Paste everything below the line into a new Claude Code session opened in `/home/mikhil-shetty/Desktop/Files/AgentOS`.

---

We continue **Track 1** of AgentOS. Session part 1 (`docs/prompts/track-1-lora-train.md`) did step 1 (read-only, no cost) and stopped. **Read that prompt in full first: its steps 2–9, eval gate, render rule, RunPod notes and rules all still apply.** This prompt adds what part 1 found (2026-12-20). Do not repeat the checks marked "Done" unless a step needs fresh data (for example GPU stock).

## Done in part 1 (facts, with sources)

**RunPod (read-only)**
- No pods. One volume: `gemma31b-vol`, `wggleccr1u`, 100 GB, EU-SE-1.
- EU-SE-1 GPUs: **A40 48 GB** (stock High, 0.59 USD/h secure), RTX A6000 48 GB (Low), RTX A5000 24 GB (Low). No 80 GB GPU there. A100 80 GB is in other data centres only (secure 2.09–2.19 USD/h), so it needs a new volume or no volume.
- **Account balance: about 9.99 USD** (spend limit 80). This caps the session. Ask me about a top-up before any plan that costs more than about 7 USD.
- SSH key `runpodctl-ssh-key` is on the account (fingerprint matches the local `.pub`). `RunPod-Key-Go` is also still on the account.

**Model weights (Hugging Face API + model card)**
- `thinkingmachines/Inkling-2-Mini` is **not bf16**. It is one 19.5 GB file in **mixed NVFP4 and MXFP8** (`quantization_config: modelopt NVFP4`). NVIDIA NeMo docs: experts are NVFP4 in layers 0–19 and MXFP8 in 20–23; the other weights are bf16/fp32. No official bf16 repo was found. A full bf16 copy is about 53 GB (Unsloth docs), larger than an A40.
- Architecture: `Inkling2LoopForConditionalGeneration`, `model_type inkling2_loop`, built into `transformers` (`library_name: transformers`; no remote code seen). 24 layers, hidden 2304, 128 experts, 8 per token, layers 6–17 looped 3 times, vision tower, MTP head.
- Licence: Apache 2.0. **AUP** (https://thinkingmachines.ai/model-acceptable-use-policy/, updated 2026-07-15): no clause limits fine-tuning. A modified model is still "Model Materials" under the AUP. Shipping in a product is allowed; we are responsible for our users' compliance, and must disclose known limits and that users talk to an AI where the law or materiality needs it. No naming or attribution rule for derivatives. Tell me if you see a reason this changes D22.

**GGUF and llama.cpp**
- Local file `~/models/inkling-2-mini/Inkling-2-Mini-UD-Q4_K_M.gguf`: header says `general.architecture = inkling2_loop`, mainline tensor names (`blk.N.attn_q/k/v/output/gate`, `ffn_*_exps` with `.scale`, `loop_*`). It loads in llama.cpp b13171 (a ggml-org mainline build).
- The Unsloth GGUF repo has **two layouts**: root files (Unsloth's looped layout, need Unsloth's llama.cpp build) and `Mainline_Support/*.gguf_file` (mainline layout, byte-equal tensors). Mainline needs b12611 or later. **Not checked:** which of the two the local file is (compare its sha256 with the HF repo LFS hashes).
- **Converter:** mainline `conversion/inkling2.py` at tag b13171 registers `Inkling2LoopForConditionalGeneration`, and `modify_tensors` maps PEFT names on purpose: `self_attn.*_proj.linear.weight` and the attention output gate `self_attn.o_proj.gate_proj.weight`. So **attention LoRA (q, k, v, o, output gate) can convert** with `convert_lora_to_gguf.py --base <dir with config.json>`. Expert LoRA is risky: the converter reorders `w13` rows, which a LoRA A/B pair does not follow. Keep the default plan (no expert LoRA). Not yet run end to end.

**Chat template and render (local, no cost)**
- The GGUF chat template and HF `chat_template.jinja` are **byte-identical**.
- The template wraps each assistant turn in `{% generation %}`, so HF `apply_chat_template(..., return_assistant_tokens_mask=True)` gives the assistant-only loss mask directly. Use that, not string search.
- The template has no generation prompt; the model writes its own role token. Tool-call keys are sorted (`dictsort`).
- **Training-set issue:** all 7,594 tool calls in `kept-all.jsonl` hold `arguments` as a **JSON string**. The template stops with "tool call arguments must be a parsed object". llama-server parses them at run time. **The training loader must `json.loads` the arguments on load** (filter on load; the data file stays unchanged).
- Render check done for **all 7,594 assistant steps**: llama-server `/apply-template` (with `reasoning_effort: none`) on each prefix that ends before an assistant turn equals a local Jinja render with parsed arguments, and the full training text starts with each prefix. **0 mismatches.** Script: `training/lora-2026-12-20/scripts/render_check.py` (args: data file, template file, server URL). Note: `/apply-template` refuses a chat that ends on an assistant tool call, so the check uses prefixes.
- Still to do on the pod: the same check against the real HF tokenizer `apply_chat_template` (the local check used plain Jinja with an HF-like `tojson`).

**Token lengths (measured with the GGUF tokenizer via llama-server `/tokenize`)**
- 3,070 examples: min 1,294, median 2,232, p90 2,807, p99 3,376, **max 4,025** (`main-suggest-3768`). Total **6.86M tokens per epoch** (13.7M for 2 epochs). 2.72 characters per token.
- So `max_seq_length = 4096` truncates nothing. Do not use 2048 (most examples would be cut).

**Web: what others did (secondary sources, check before you rely on them)**
- Unsloth fine-tune guide (https://unsloth.ai/docs/models/inkling-2-mini/fine-tuning) loads `unsloth/Inkling-2-Mini` with `load_in_4bit=True`; it quantizes the routed experts on load (14.5 GiB after load). Unsloth keeps the loop message gates (`message_gate.down_proj`) out of 4-bit; plain transformers 4-bit quantizes them and the loss starts at 3.4–3.9 instead of 0.4–1.2. **So use Unsloth, or keep those gates in bf16 yourself.** Assistant-only loss: `train_on_responses_only(instruction_part="<|message_user|>", response_part="<|message_model|>")` — but our tool turns sit between, so prefer the template's generation mask.
- Unsloth benchmarks (LoRA r16 with experts, batch 1 × GA 4): A100 80 GB, 2048 ctx, 9.09 s/step, peak 29.4 GiB. RTX PRO 6000, 1024 ctx: 25.7 GiB. A 96 GB card: 16-bit LoRA peak 59 GB, QLoRA peak 25 GB. These include expert LoRA; attention-only uses less.
- Unsloth can **train a LoRA directly on a GGUF** (https://unsloth.ai/docs/get-started/fine-tuning-llms-guide/gguf-training; `gguf_file=…, gguf_packed=True`, needs transformers ≥ 5.18 and `gguf>=0.17.0`) and export a llama.cpp LoRA GGUF (`save_pretrained_gguf(..., save_method="lora")`). Its Inkling table lists UD-Q4_K_M: 15.9 GB after load, peak 46.7 GB at 1024 ctx with expert LoRA, eval loss equal to bf16. It says a LoRA trained on a 4-bit GGUF transfers to Q8_0 and BF16, and llama.cpp perplexity with the adapter matches Unsloth's within 0.14%. **Not stated:** whether it reads the mainline-layout file or only Unsloth's root layout, and which layout its LoRA export uses.
- Community run (https://ai-muninn.com/en/blog/inkling-own-work-sft): RTX 5090 32 GB, Unsloth 2026.11.13, transformers 5.24.0, bitsandbytes 0.50.2, NF4 QLoRA on attention q/k/v/o + output gate, r16 α16, LR 2e-4, 2 epochs, 2048 ctx, 1.1 h, 25.6 GiB reserved. Trained on NF4, served on the official NVFP4 in vLLM: 125 → 117 of 144 (the drop mixes engine and weight form). Lesson: right-truncation removed all answer tokens from 470 examples; measure lengths after the template (done above).
- NVIDIA NeMo AutoModel dequantizes NVFP4/MXFP8 experts to bf16 on load; its recipes run on GB200; to serve LoRA on the released checkpoint it says "train the attention projections only".

## Decision for me at step 2 (ask, then wait)
The lesson from the gemma project: train and serve on the same base form. Two ways fit the A40:
- **A. Unsloth on the served GGUF** (`Inkling-2-Mini-UD-Q4_K_M`, same file the eval uses), attention-only LoRA, export a LoRA GGUF. Gain: same base form for train and serve. Risk: the layout question above; check it first on the pod (load + a 2-step test + export + `llama-server --lora` load on the laptop) before the full run.
- **B. Unsloth 4-bit on the HF checkpoint** (`unsloth/Inkling-2-Mini` or the official repo), attention-only LoRA, convert with mainline `convert_lora_to_gguf.py`. Gain: the converter path is proven in code. Cost: trains on NF4, serves on Q4_K_M (the gemma failure mode).
- My lean: A, with B as the fallback if A's layout check fails. Give your own recommendation after you read the Unsloth source on the pod.

Cost estimate to confirm (not measured): 13.7M tokens for 2 epochs. Unsloth A100 rate ≈ 900 tokens/s with expert LoRA; A40 is slower but attention-only is lighter. Guess 5–9 h on A40 ≈ 3–5.5 USD. Measure tokens/s in the 2-step test and give me a real figure before the full run. Free space on `gemma31b-vol` is **not checked** (needs a pod, or ask me).

## Not checked yet
- Which layout the local GGUF is (sha256 vs HF hashes), and which layout Unsloth reads and writes.
- HF tokenizer render vs llama-server render (local Jinja only so far).
- Whether `transformers` (version?) loads the NVFP4 checkpoint on an Ampere GPU (A40) or needs dequant; whether `peft` targets the attention output gate by name.
- Unsloth version pins that support Inkling (release v0.1.924-beta added it; pin what works on the pod).
- `convert_lora_to_gguf.py` end to end on a real adapter, and `llama-server --lora` with it.
- Free space on `gemma31b-vol`; GPU stock at start time.
