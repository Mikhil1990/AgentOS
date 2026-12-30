# Session prompt: Track 1, second LoRA: verify the setup, then train (A40)

Paste everything below the line into a new Claude Code session opened in `/home/mikhil-shetty/Desktop/Files/AgentOS`.

---

We continue **Track 1** of AgentOS. The second LoRA (attention + routed experts, A40) is prepared but **not started**. Before any paid training, this session **checks that everything we learned in earlier sessions and from the web is in the config**, reports, and then waits for my "go".

## Order of work

```
1. read the sources  ->  2. checklist report (me: go / change)  ->  3. pod: --check + 2-step test  ->  4. full run  ->  5. eval
   (free)                  (free, I decide)                          (<= 1 USD, approved)             (ask first)
```

Do not start step 4 without my "go". Steps 1 and 2 cost nothing.

## State (2026-12-21)

- First LoRA (alpha 32, rank 16, attention only, data without thinking) fixed 82 of 134 failed cases but broke others.
- Half-strength test on the first adapter: 8 of 13 broken cases pass, 10 of 12 fixed cases still pass (full strength: 0 and 12). **So strength matters: second run uses alpha 16 for attention (rank 16) and alpha 2 for experts (rank 2): strength 1 for both.**
- A40 memory test passed: attention + experts, peak 36.8 GiB of 44.4 at 5,120 tokens, about 500 tokens/s, 58.3M trainable values. Expert LoRA export to GGUF checked against Unsloth's own math (0.16% difference, only f16 rounding) and loads in `llama-server --lora`.
- Data: `training/data-gen-2026-12-21/think-glm.jsonl`, 3,034 examples, 7,508 model turns. Lookup rule A is in (exact name acts; description-only looks up first; target in STATE uses the handle). 18 examples with invented addresses and 14 with replies about a removed guess were dropped. Thoughts were written by GLM Flash (Fireworks), 0.53 USD, after a 13-turn comparison with the base model's own thoughts.
- The harness **drops earlier thoughts** (`crates/harness/src/server.rs`: `Reply` has no reasoning field). So training uses **one sample per model turn**, loss only on the last turn and its thought: 7,508 samples, 16.2M tokens, longest 4,057 tokens (`render-lengths.jsonl`). Estimated 9 h, about 5.3 USD. I chose this plan (option B).
- RunPod balance 24.85 USD (checked 2026-12-21). A40 is 0.59 USD/h in EU-SE-1. No pod exists.
- **Open: new examples.** The data is still under target for safety (2%), error-then-recovery (12%, fell from 20% when the "guess, fail, find" paths were removed) and multi-turn (1%), and has no example where a find tool gives the answer. **Ask me first**: train now (A) or add about 600 new examples with the API first (B, about 0.5 USD, +1 to 2 h). If I say B, redo the pilot-of-50 for the new examples, show me 5 in full, and wait for my OK.

## Read first

1. `docs/04b-inkling-lora-review.md` (how the model works, where LoRA goes, section 9 "Not checked").
2. `docs/prompts/track-1-lora-train.md` (render rule, **eval gate**, RunPod lessons), `track-1-lora-train-2.md` (checked facts and web notes), `track-1-lora-train-3.md` (the plan of this run).
3. `docs/runpod.md`, `training/lora-2026-12-21/scripts/` (`train.py`, `train.sh`, `render_check.py`, `check_export.py`, `setup_pod.sh`), `training/lora-2026-12-21/memtest/mem.log`.
4. `training/data-gen-2026-12-21/` (`fix.py`, `think_glm.py`, `think-glm.jsonl`, `pilot-report.md`, `glm-think-test.jsonl`), and `training/data-gen-2026-12-19/report.md`.
5. `~/.claude/projects/-home-mikhil-shetty-Desktop-Files-AgentOS/memory/lora2-state.md`.

## Step 1-2: the checklist report (free)

Make **one table**: item | where we learned it | what the config does now | verdict (ok / wrong / not checked) | evidence (file, line, or URL). Check every row against the real files (`train.py`, `train.sh`), not against memory. Rows to cover at least:

**Training settings** (sources: `04b` section 5 and 7, `track-1-lora-train-2.md` web notes, Unsloth fine-tune guide and LoRA hyperparameter guide, Thinking Machines "LoRA Without Regret")
- Learning rate 1e-4, 5 warm-up steps, linear decay, weight decay 0, dropout 0, grad clip 1.0, seed. Web says about 2e-4 as a start and the best rate is about the same for all ranks.
- Rank 16 attention; rank 2 per expert (rule: total rank / active experts = 16 / 8); alpha / rank equal for both (the code asserts it). Does the learning rate suit rank-2 experts?
- 1 epoch, batch 1, accumulate 16: about 444 steps. Checkpoint every 10% with held-out loss (100 fixed turns).
- Which parts get LoRA: q, k, v, o, output gate, `mlp.experts.gate_up_proj` and `down_proj`, all 24 layers. No router, no message gates. Check that no vision or MTP part is trained.
- `max_seq_length` 5,120; right-truncation lesson (a community run lost all answer tokens in 470 examples): the code asserts length and loss tokens > 0.

**Data and loss** (sources: `track-1-lora-train.md` render rule, `04b` section 6)
- Render equals run time: one sample per turn, earlier thoughts dropped, loss mask only after the prefix. Run `--check` on the pod and read its numbers.
- Test cases are never in the training data (`checks.py` test-set match ran on every case). Held-out split by area, seeded.
- A hand read of at least 30 random GLM thoughts (for hindsight, invented facts, or leaks of the next reply), and 10 of the rewritten lookup examples.
- Anything in `04b` section 6 "habits": thinking present, lookups before changes, no invented addresses.

**Base and export** (sources: `track-1-lora-train-2.md`, `memtest/`)
- Same base file as served (`Inkling-2-Mini-UD-Q4_K_M.gguf`, sha256 starts `78fcedcf93c5d1bf`), same pins as `setup_pod.sh` (Unsloth 2026.12.13, transformers 5.24.0, peft 0.22.0).
- Export folds the expert alpha into `lora_b` (checked: llama.cpp alpha 16 for the whole file). The final GGUF must be checked again with `check_export.py` after the real run.
- Unsloth's own Inkling notes (gradient checkpointing, "smart gradient offload", FlexAttention): anything that changes memory or speed between the 2-step test and a real 444-step run.

**Pod and money** (source: `docs/runpod.md`, `track-1-lora-train.md` lessons)
- `AUTOSTOP` in `train.sh` reads the pod id from `/proc/1/environ`; `setsid nohup`; rsync flags `-rlt --no-owner --no-group --no-perms`; SSH key `~/.runpod/ssh/runpodctl-ssh-key`; a pod reads account keys only at boot.
- A self-stop watchdog (last time: 2.5 h) must be longer than the run now. Decide a value and a cost cap. `train.sh` allows 14 h.
- Resume (`resume.pt`) was only tested in the same process, not after a pod restart. Say so, or test it.
- Progress: write a line every 30 minutes (step, loss, tokens/s, cost so far) and copy the log to the laptop each time. Never leave the pod on when idle.

**Web check (one pass, with links):** the current Unsloth Inkling-2-Mini fine-tune page and the Thinking Machines LoRA page. Look for anything we do not use yet: known bugs with expert LoRA, recommended learning rate for MoE, router or loop handling, dtype of the LoRA weights. Mark each as in config / not needed / change.

End the report with: verdict first, the changes you propose (one line each, with the cost of each), and the **"Not checked"** list. Then ask me with "Your call:" and one-letter options.

## Step 3: pod tests (approved: up to 1 USD, one A40 pod)

Only after I say go on the checklist.
1. Start the pod, copy `train.py`, `train.sh` and the data (`think-glm.jsonl` to `/workspace/work/lora2/data/`). Start a watchdog.
2. `train.py --alpha 16 --check`: all 7,508 samples encode, prefix equal, loss only on the last turn. Read the numbers.
3. `--steps 2 --accum 2 --val-n 4`: finite loss, memory, the held-out loss path.
4. If anything fails, stop the pod and tell me. If all passes, **ask me for the full run**, with the measured speed, time and cost. Do not start it before my answer. Stop the pod while you wait.

## Step 4-5: full run and eval

Same as `track-1-lora-train-3.md` steps 4 and 5: full run with 30-minute status lines, then the laptop native run of the 25 cases and v0, v1, v2, the **eval gate** from `track-1-lora-train.md` without change, count of first turns with thinking, llama.cpp against Unsloth held-out loss, report `training/lora-2026-12-21/report.md`, decision **D59** in `docs/README.md`. Say in the report that data and experts changed at once, and give the cost of an attention-only run on the same data.

## Rules

- Simple English, short answers, workflow words. Say what you did not check. End questions with "Your call:" and one-letter options.
- Money: nothing beyond the approved pod test without my "go". Stop the pod when it is not needed.
- The repo is public: never write or print a key. Never train on the test cases. Do not edit test cases or the old data files.
- Commit or push only when I ask.
