# 04b — Inkling-2-Mini: how the model works and where LoRA should go

Research only, 2026-12-21. No training, no pod, no paid step, no change to code or data.

Source marks: **[code]** read in source, **[ours]** measured on our files, **[primary]** paper or vendor page, **[secondary]** someone else's report, **[inference]** my conclusion.

## 1. Verdict

- **Keep the adapter on attention, in all 24 layers, for the next run.** The placement is sound and the export is correct. It is not proven to be the best placement.
- **Change the training data first.** It teaches two habits that match the failures: never think, and act before looking.
- **Lower the strength (alpha 32 to 16) only if the free half-strength test supports it.** Strength is still untested.
- **Do not drop layers 6-17.** They are 36 of the 48 layer visits, and removing them gave no net gain.

## 2. One forward pass, and where the adapter sits

```
tokens -> layers 0-5 --+--> PASS 1: layers 6-17 --+
          [A]          |    [A] no messages       | two saved states
                       |                          v
                       +--> PASS 2: layers 6-17 (same weights, same [A])
                       |    gated messages into Q, K, V, MoE
                       |                          | two saved states
                       |                          v
                       +--> PASS 3: layers 6-17 (same weights, same [A])
                                                  |
                                                  v
                                       layers 18-23 [A] -> answer

[A] = attention adapter (q, k, v, o, output gate)
Uses per token: layers 0-5 once, layers 6-17 three times, layers 18-23 once
```

1. Layers 0-5 read the text once. Their result is saved.
2. The core (6-17) runs three times. Passes 2 and 3 **start again from the saved result**, not from the end of the previous pass.
3. The previous pass reaches the next one only through the messages. Each message passes a learned gate.
4. Only pass 3 goes on to layers 18-23.

**Diagram against code.** The main flow is correct. These points are missing from it or need more detail [code: `modeling_inkling2_loop.py` v5.24.0, `inkling2-loop.cpp` b13171]:

| Diagram | Code |
|---|---|
| Two residual blocks from the previous pass | Correct: the state after layers 6-11, and the final state of the pass |
| A gate per message | Two gates: one lets the message in, one **removes** part of the current state |
| Residual blocks only in the message part | Every layer also mixes earlier blocks into its attention and MoE inputs, and so does the final output |
| Convolutions on K/V in full-attention layers | Sliding layers have fixed K/V convolutions too. Every layer also has one after attention and one after the MoE |
| Pass 1 drawn like the others | Pass 1 gets no messages, so the message gates do nothing there |

`docs/README.md` D56 says "layers 6-18". The end is exclusive, so the core is 6-17.

## 3. What one adapter does over three passes

- **Same change, three times.** One adapter pair serves all three passes. It cannot learn "do this only in pass 3". [code]
- **Gradients add up.** The same weights are used three times, so training sums the three gradients. Passes 1 and 2 affect the answer only through the gated messages; pass 3 affects it directly. [code + inference]
- **The effect can grow.** A change in pass 1 alters the messages to pass 2, and so on. The same adapter size therefore has more influence in the core. We have not measured how much. [inference]
- **llama.cpp does the same.** Extra passes point to the same weights, and the adapter is found by weight name, so it applies in all three passes with strength alpha / rank. [code: `post_arch_tensors`, `build_lora_mm`]
- **The export is correct.** All 240 tensors in our GGUF adapter match the trained ones (largest difference 0.05%, from rounding), and alpha is 32 in both. [ours]

**Size of the trained change per layer** (norm of the adapter change, not divided by the size of the base weight) [ours]:

| Layers | Size | Uses per token |
|---|---|---|
| 0-5 | 0.53 to 0.58 | 1 |
| 6-17 | 0.59 to 1.10 | 3 |
| 18-23 | 1.13 to 1.47 | 1 |

The largest changes are in 18-23. So "adapter without 6-17" still keeps the strongest part, but loses the layers it was trained together with. That test shows the parts depend on each other. It does not show that the core is a bad place for LoRA.

## 4. Which parts should get LoRA

| Part | What it does | Next run | Why |
|---|---|---|---|
| Attention q, k, v, o, output gate | Chooses what to read from the request, state, tools and results | **Yes, all 24 layers** | Our task is mostly choosing from text in the prompt. It fixed 82 of 134 failed cases, it fits the A40, and export is proven |
| Routed experts | Transform what was read | **Not yet; second choice** | General evidence favours them (section 5), but they need a larger GPU and training is about 405M parameters against 8.7M |
| Message gates | Decide how much of the last pass is kept | **No** | They act only in passes 2 and 3 and steer the loop itself. No evidence found. Unsloth keeps them out of 4-bit because errors there harm the loss |
| Router | Picks 8 of 128 experts | **No** | A small change swaps experts, in up to three passes. No evidence that we need it |

**Expert export: the earlier warning is too strict.**
- The row reorder applies only to original checkpoint names (`w13_weight`). Unsloth exports experts as `gate_up_proj`, which is already in the right order, so the converter skips the reorder. [code]
- llama.cpp can apply a LoRA per expert (`build_lora_mm_id`). [code]
- We have not run an expert export. Test one with a 2-step adapter before paying for a full run.

**When to add experts:** if the corrected data still leaves the *training* loss high, or fixed cases stay wrong although the model thinks and looks up. That would point to too little capacity. The present failures do not.

## 5. What the web says

| Claim | Mark |
|---|---|
| Attention-only LoRA does clearly worse than LoRA on the MLP/MoE, also at equal parameter count, on a dense model and on Qwen3-30B MoE ([Thinking Machines](https://thinkingmachines.ai/blog/lora/)) | primary; **against our placement** |
| For MoE they used one LoRA per expert, with rank = total rank / active experts (same page). For us: 16 / 8 = rank 2 per expert | primary; the number for us is inference |
| The best learning rate is about the same for all ranks, and about 10x that of full fine-tuning (same page) | primary |
| Unsloth's Inkling example uses attention + experts, r 8, alpha 8, lr 2e-4, and says to turn experts off when memory is short ([guide](https://unsloth.ai/docs/models/inkling-2-mini/fine-tuning)) | primary for the tool; no quality comparison |
| Alpha = r or 2r, 1-3 epochs, lr 2e-4 as a start ([Unsloth](https://unsloth.ai/docs/get-started/fine-tuning-llms-guide/lora-hyperparameters-guide)) | secondary; our 2r is inside the normal range |
| In models that reuse layers, **a separate LoRA per loop** recovers quality lost by sharing ([Relaxed Recursive Transformers](https://arxiv.org/abs/2410.20672)) | primary, but for building such models, not for tuning a finished one |
| LoRA on only the most-used experts matched LoRA on all experts in two small MoE models ([MoE-Sieve](https://arxiv.org/html/2603.24044)) | primary, preprint |
| LoRA forgets less than full fine-tuning, but learns less ([Biderman et al.](https://arxiv.org/abs/2405.09673)) | primary |
| llama.cpp and Unsloth perplexity agree within 0.14% with an adapter ([Unsloth GGUF](https://unsloth.ai/docs/get-started/fine-tuning-llms-guide/gguf-training)) | vendor claim; not stated for Inkling |

**Gap:** I found no study of one LoRA shared over all passes of a finished looped model. A separate LoRA per pass is a reasonable idea, but neither the PEFT setup we used nor llama.cpp's name lookup supports it without new code. Not recommended now.

**Over-training signs:** held-out loss rises while training loss falls; behaviour outside the data gets worse; outputs become uniform. We see the second and third. We cannot judge the first, because held-out loss was measured only before and after training.

## 6. Why cases broke: data, strength or layers?

**Most likely the data. Strength may add to it. The layer choice has the weakest evidence.**

**Habit 1: no thinking.** None of the 7,594 assistant turns in training contains thinking. [ours] We train and serve with effort `none`, but the base model still writes a short thought at that setting. In the 6 broken cases with captured thinking:

| Setup | Passed | Wrote a thought on the first turn |
|---|---|---|
| No adapter | 6 of 6 | 6 of 6 |
| Full adapter | 0 of 6 | 0 of 6, and none on any later turn |
| Without 6-17 | 2 of 6 | 1 of 6 |

So the adapter removed the thinking step. It is a strong lead, not full proof: without 6-17, `devices-open-002` passed with no thinking at all. Part of the loss drop (1.09 to 0.157) may also be only "stop thinking", so that number does not prove better decisions. [inference]

**Habit 2: act at once.** From `kept-all.jsonl` [ours]:

| What the example does | Count |
|---|---|
| Changes something at once | 1,727 (56%) |
| Looks up first, then changes | 503 (16%) |
| Looks up, then only talks | 752 (24%) |
| Only talks | 88 (3%) |

- `network.open` (93), `devices.open` (46) and `slides.create` (64) have **no** example where the model looks before its first try. Some look only after the first try fails.
- 7 examples call `devices.open` with `headphones` at once. Test `devices-open-002` ("connect the headphones") fails for exactly that call.
- 14 of 17 `bookmarks.create` calls use a web address that is not in the request, state or results. Test `bookmarks-create-001` fails because the model invents an address.
- 172 examples are `tools.find`, then `suggest`. Test `apps-open-004` fails with that same pattern.

**Evidence against data as the only cause:** all 49 `tabs.set` examples look up first, but `tabs-set-002` still acted at once. The habit spreads to other actions, or the strength is too high.

**Some tests are stricter than the spec.** `01` lets `network`, `device` and `printer` take a **handle or name**. Tests `network-open-005`, `devices-open-002` and `print-create-002` accept only the lookup path. So 3 of the 13 broken cases made a legal call. Data and tests need one common rule.

## 7. Recommended next run

| Setting | Last run | Next run | Reason |
|---|---|---|---|
| Thinking in data | none | Short thought before each call, written by the **base model itself** | Keeps the behaviour we want to protect |
| Lookup examples | 16% | More, mainly for network, devices, slides, bookmarks, print | Removes "act at once" |
| Invented addresses | 14 of 17 bookmarks | 0 | Teaches a real fault |
| LoRA parts | attention, 24 layers | the same | Section 4 |
| Rank / alpha | 16 / 32 | 16 / **16** if test 1 supports it, else 16 / 32 | Less push on layers that run 3 times |
| Learning rate | 1e-4 | the same | Already below Unsloth's 2e-4 |
| Epochs | 2 | **1 first**, then decide | Average training loss was 0.169 in the last 45 steps of epoch 1 and 0.142 in the last 45 of epoch 2. Without a held-out loss at step 182, we cannot tell learning from memorising. Test 4 can show it |
| Checks while training | only start and end | Held-out loss and 25 fixed test cases at each saved checkpoint | Finds over-training early |

**Rule for lookups (proposal):** exact name given ("start docker") -> act. Description only ("the hotel wifi", "the headphones") -> look up first. Already in STATE -> use the handle.

**Cost estimate (A40, 0.59 USD/h).** The last run took 6.7 h, about 4 USD. One epoch on the same data is about 3.4 h, **about 2 USD**. Added thinking and lookups make the text longer: allow **2.5 to 3 USD**. Making the new data costs extra and is not estimated. An expert LoRA needs another GPU: Unsloth reports a 46.7 GB peak at 1,024 tokens, and we train up to 4,096.

## 8. Cheap tests before paying

| # | Test | Where, cost | What it decides |
|---|---|---|---|
| 1 | **Half strength** on the 13 broken + 12 fixed cases (`half` step in `layer_test.sh`), with thinking captured | Laptop, about 15 min, free | Thinking returns and fixes stay -> strength matters, use alpha 16. Nothing changes -> data |
| 2 | **Thinking put back:** full adapter on the 13 broken cases, with the base model's first thought already in the reply | Laptop, free, small script | Cases pass -> missing thinking is the cause |
| 3 | **Same output in both programs:** loss on the 5% held-out set in llama.cpp, assistant tokens only, same average as `train.py` | Laptop, free, small script | Should be near the pod's 1.091 (no adapter) and 0.157 (adapter). More than about 2% apart -> find the difference first |
| 4 | **Epoch 1 checkpoint** of the last run on the same 25 cases | Short pod to copy it, under 0.50 USD, **needs your yes** | Shows if epoch 2 caused damage |

Run 1 and 2 first. Test 3 compares the whole path, including all three passes; a plain perplexity run is not enough, because it also counts the prompt tokens.

## 9. Not checked

- Half strength, and any new model run: none was done in this session.
- Output of llama.cpp against Unsloth with numbers. I compared code and adapter files only.
- Adapter size relative to the base weights, and how much the effect grows over the three passes.
- Thinking in the other 7 broken cases, and in the 82 fixed cases. The fixed cases may also pass without thinking.
- Expert or message-gate LoRA export from start to end, and expert memory at 4,096 tokens.
- Whether the `ckpt-*` files are still on the RunPod volume, the account balance, and today's GPU stock and price.
- The full papers. I read the relevant parts, not every page.
- Whether the base model's thoughts are good enough to train on.
