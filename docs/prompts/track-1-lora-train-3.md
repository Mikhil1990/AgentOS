# Session prompt: Track 1, second LoRA on Inkling-2-Mini (attention + experts, A40)

Paste everything below the line into a new Claude Code session opened in `/home/mikhil-shetty/Desktop/Files/AgentOS`.

---

We continue **Track 1** of AgentOS. The first LoRA fixed 82 of 134 failed cases but broke others. This session prepares and runs the **second LoRA**: new data, and LoRA on **attention + routed experts (rank 2 per expert)**, on an **A40**.

## Read first
1. `docs/04b-inkling-lora-review.md`: how the model works, where LoRA goes, why cases broke, the "Not checked" list. It recommends attention only for the next run. **I decided differently: experts are included now.** Do not re-open this unless the A40 test fails.
2. `docs/prompts/track-1-lora-train.md`: RunPod notes, render rule, **eval gate** and rules. They still apply. `track-1-lora-train-2.md`: facts already checked.
3. `docs/runpod.md`, and `training/lora-2026-12-20/scripts/` (`train.py`, `setup_pod.sh`, `train.sh`, `export.py`, `layer_test.sh`, `eval.sh`).
4. `training/data-gen-2026-12-19/report.md` and `gen.py` (how the first data was made).

## My decisions
- LoRA on attention **and** experts. Rank 16 on attention, **rank 2 on each expert**. No router, no message gates.
- **A40 only.** Do not move to a larger GPU without asking me.
- I accept spending money. **Already approved:** one A40 pod for the memory test (step 2), up to **2 USD**. **Ask me once more**, with measured time and cost, before the full training run and before any paid data generation.

## Order of work

```
1. half-strength test (laptop) ----> alpha ------------------+
2. A40 memory test (pod) ----------> fits / token limit --+  |
                                                          v  v
3. data rules -> pilot of 50 -> my OK -> full data -> 4. train -> 5. eval
```

Steps 1 and 2 use different machines, so they can run at the same time. Do not use the laptop GPU for anything else during step 1.

## Step 1: half-strength test (laptop, free, about 15 min)
- Run only the `half:0.5:0` setting of `layer_test.sh`, on `broken.txt` (13) and `fixed.txt` (12). **The script as written runs all three settings and overwrites the saved `no617`, `none` and `server.log` files.** Run a copy with only `half`, and a different log name.
- Also save the model's thinking (`reasoning_content`). `training/lora-2026-12-20/raw-think/` has earlier captures for 6 cases; the script that made them is not in the repo.
- Compare with: full adapter 0 of 13 and 12 of 12; no adapter 9 of 9 checked; without layers 6-17, 6 of 13 and 5 of 12.
- **Decides alpha.** Most broken cases pass and most fixed cases still pass -> strength 1 (attention r16/alpha 16, experts r2/alpha 2). No real change -> strength is not the cause; tell me and recommend a value. This result is for the attention-only adapter, so it is only a guide for experts.

## Step 2: A40 memory test (pod, approved up to 2 USD)
Question: does attention + experts fit on the A40 with our **longest** sample?

Known numbers:
- Attention only, longest samples, batch 1: peak **40.4 GiB** (43 GB) measured on the A40.
- Expert LoRA at rank 16 is about 405M values with attention (Unsloth). At rank 2 expect roughly 50M (estimate).
- Unsloth reports 46.7 GB peak for rank 16 with experts at 1,024 tokens. Its batch size is not stated, so do not compare directly.

Do this:
1. Read-only first: `runpodctl pod list`, balance, A40 stock and price in EU-SE-1, and what is on the volume `gemma31b-vol` (`wggleccr1u`).
2. Make the training script ready **before** the pod starts. Work in a new folder `training/lora-2026-12-21/`; leave the old run as it is.
3. Expert setup in Unsloth 2026.12.13 (read from its source, not run yet):
   - Experts are 3D parameters, so they go through `target_parameters` (`mlp.experts.gate_up_proj`, `mlp.experts.down_proj`), not `target_modules`. Our old `target_modules` is a regex string; check that both work together.
   - Use `rank_pattern` and `alpha_pattern` for the expert rank. `cap_expert_lora_rank` in `unsloth/models/_utils.py` builds the same patterns; copy its key format.
   - Keep alpha / rank **equal** for experts and attention. Without `alpha_pattern`, rank 2 with alpha 16 would give the experts 8 times the strength.
   - Print the trainable parameters, and the rank and scaling of one expert and one attention module. Stop if the experts are not there.
4. Test with the longest sample in batch 1, two optimizer steps, then evaluation. The longest current sample is 4,025 tokens. **The new data will be longer** because of the thinking text, so also test at 4,608 and 5,120 tokens (join samples to reach the length). Record peak memory and tokens per second for each length. Memory must include the optimizer state, so measure after step 2, not step 1.
5. Pass: peak at least 2 GiB under the card's usable memory, finite loss, no out-of-memory.
6. If it does not fit, try in this order and measure each: Unsloth `offload_layers` (same training, slower), 8-bit AdamW, shorter maximum length. If all fail, stop the pod and ask me.
7. **Export test on the same pod:** save the 2-step adapter as a LoRA GGUF, and copy it to the laptop. Then load it in `llama-server --lora`. Expert LoRA export was never run by us. Check that expert tensors (`ffn_gate_up_exps`, `ffn_down_exps`) are in the file, that the output changes, and that the strength is right: Unsloth should fold different alpha values into `lora_b`, because llama.cpp reads one alpha per file.
   A 2-step adapter changes very little. If the output looks the same, compare token probabilities or raise the `--lora-scaled` value.
8. While the pod is on, copy the epoch 1 checkpoint of the last run (`ckpt-*`, about step 180, if it still exists).
9. **Stop the pod** and confirm that it is stopped. Report the cost.

## Step 3: new data
Keep the shape of `kept-all.jsonl` and its checks (`validate.py`, replay, D57 checks, test-set match). Do not change the old file; write a new one.

**What to fix (measured in the old data)**
- None of the 7,594 assistant turns has thinking. The base model thinks briefly even with effort `none`; the adapter stopped that.
- 1,727 examples change something at once; 503 look up first. `network.open` (93), `devices.open` (46) and `slides.create` (64) never look before the first try.
- 14 of 17 `bookmarks.create` calls use an address that is not in the request, state or results. Remove or repair them. Also check the 75 of 87 `web.open` calls of this kind: a well-known site may be fine, a made-up page is not.
- 172 examples are `tools.find` then `suggest`. Add examples where a find tool does give the answer.
- Still under target from D58: safety 2%, error-then-recovery 20%, multi-turn 1%.

**Lookup rule (my proposal; confirm with me before generation)**
- Exact name given ("start docker") -> act.
- Only a description ("the hotel wifi", "the headphones") -> look up first.
- Target already in STATE -> use the handle.
- Three tests (`network-open-005`, `devices-open-002`, `print-create-002`) reject a direct call by name, although spec `01` allows it. With this rule they stay correct. **Do not edit test cases.**

**Thinking text**
- Source: the **base model** on our own laptop server, so it keeps its own style and costs nothing. Keep it short.
- For each assistant turn, send the messages before it. Keep the thought only if the base model then makes the same call as the example. Decide in the pilot what to do with the others, and show me how many there are.
- 7,594 turns may take many hours on the laptop. Measure the speed in the pilot before you promise a time.

**Check the render before full generation**
- The template writes `reasoning_content` as a `<|content_thinking|>` block. Check that the assistant loss mask covers it.
- Find out if the harness sends earlier thoughts back to the model in the next turn. I found no `reasoning` handling in `crates/`, so it probably drops them. Training text must match the run-time text: if earlier thoughts are dropped at run time, training must drop them too (for example one sample per assistant turn).
- Run `render_check.py` again on the new data, and measure token lengths. Nothing may be longer than the limit from step 2.

**Pilot:** 50 examples across areas. Show me 5 in full, the rejects by cause, the thinking match rate and the time and cost for the full set. Then wait for my OK.

## Step 4: training (ask me first, with measured time and cost)
| Setting | Value |
|---|---|
| Parts | attention (q, k, v, o, output gate) + routed experts, all 24 layers |
| Rank | 16 attention, 2 per expert |
| Alpha | from step 1, same alpha / rank for both |
| Learning rate | 1e-4, 5 warm-up steps as before |
| Epochs | 1 first; a second only if held-out loss still falls |
| Batch | 1, accumulate 16 |
| Checkpoints | every 10%, each with **held-out loss** (the last run had it only at the start and end) |

- Same base file as we serve: `Inkling-2-Mini-UD-Q4_K_M.gguf`, with the same pins as `setup_pod.sh`.
- Resume and AUTOSTOP must work with the new adapter. Test the resume in step 2 if time allows.
- Two things change at once (data and experts). So if the result is better or worse, we cannot say which one caused it. Say this in the report. If I want to know, the cheap extra run is attention only on the new data; give me its cost.

## Step 5: evaluation and report
- Laptop, native run. First the 25 cases (`broken.txt`, `fixed.txt`), then v0, v1 and v2 in full. Last time the run was partial.
- Use the **eval gate** in `track-1-lora-train.md` without change. Also count how many first turns contain thinking.
- Check that llama.cpp and Unsloth agree: assistant-token loss on the held-out set in llama.cpp against the pod's value (method in `04b`, section 8, test 3).
- Report: `training/lora-2026-12-21/report.md`. Verdict first, cost, losses, scores against base and against the first LoRA, 5 worst regressions read by hand, "Not checked". Add decision **D59** to `docs/README.md` (attention + experts, new data rules).

## Rules
- Simple English, short answers, workflow words. Say what you did not check. End questions with "Your call:" and one-letter options.
- Stop the pod when it is not needed. Never leave it on while you wait for me.
- The repo is public: never write or print a key. Never train on the test cases.
- Commit or push only when I ask.
