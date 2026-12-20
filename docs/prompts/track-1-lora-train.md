# Session prompt: Track 1, first LoRA on Inkling-2-Mini (RunPod)

Paste everything below the line into a new Claude Code session opened in `/home/mikhil-shetty/Desktop/Files/AgentOS`.

---

We continue **Track 1** of AgentOS. The base model is **Inkling-2-Mini** (D56). The first training set is done (D58): **3,070 examples**. This session trains the **first LoRA** on a **RunPod GPU pod**, brings the adapter back, and tests it on the laptop with the native run (D54) against the base model.

## Read first
1. `docs/README.md`: decisions D1–D58. Settled; do not re-open. Most relevant: D22 (licences), D54 (native run), D56 (base model, and its open items), D57 (data strategy), **D58 (this data set)**.
2. `training/data-gen-2026-12-19/report.md`: what is in the set, what is under target, and the "Not checked" list.
3. `docs/04-local-model-strategy.md`: section 9 (fine-tune memory: a full fine-tune of 26.4B needs about 400 GB, so **LoRA only**) and section 10.
4. Native run: `training/v1-native-2026-12-19/scripts/native.sh` (llama-server flags), `training/apps-native-2026-12-19/scripts/compare.py`. Base results: v0 **88 of 148** (`training/model-search-2026-12-19/raw/inkling-none-native.txt`), v1 **92 of 148** (`training/v1-native-2026-12-19/raw/inkling-none-native.txt`), v2 **42 of 60** (`training/apps-native-2026-12-19/report.md`).

## The training set
- File: `training/data-gen-2026-12-19/kept-all.jsonl`. One example per line: `id`, `area`, `messages` (OpenAI roles: `system`, `user`, `assistant` with `tool_calls`, `tool`), `tools` (OpenAI tool schemas, 10 to 25 tools per example). It is the exact shape that `agentos-eval` sends to llama-server in the native run (built by `server::native_messages`).
- Size: 20 MB. Median about 6,500 characters per example and at most 11,500, which is about 2k and 3.5k tokens (estimated from characters, **measure with the tokenizer**). About 6M tokens per epoch.
- The folder is **not in git** (untracked). Copy it to the pod with rsync, or ask me to commit it first.
- The test cases (`training/tests/v0`, `v1`, `v2`) are the test set. **Never train on them.** For a loss check, hold out 5% of `kept-all.jsonl`, split by `area`, with a fixed seed.

## RunPod: what is known (from my other project; read it, copy the pattern, do not edit it)
The project is `/home/mikhil-shetty/Desktop/Files/sldcBuildingSoftware/gemma-4-developer-agent`. It trained a QLoRA on a 31B on RunPod. Useful files: `docs/setup-nongpu-runpod-controller.md`, `scripts/runpod/train_sft.sh`, `scripts/runpod/setup_pod.sh`, `scripts/runpod/pull_results.sh`, `docs/prompt-lora-train-v12d-pod-session.md`, `docs/handoff-runpod-31b-hard10-session.md` (section 2), `docs/handoff-31b-v12c-decisions.md` (section 8), `docs/venv-train-setup.txt`.
- **CLI:** `runpodctl` 3.1.1 is installed at `/usr/local/bin/runpodctl`. Commands use the new form (`runpodctl pod list`, `pod get <id>`, `pod start`, `pod stop`, `network-volume list`). Set `RUNPOD_NO_UPDATE_CHECK=1` to hide the update notice.
- **Keys:** the RunPod API key is in `~/.runpod/config.toml` (`apikey`). `runpodctl` reads it by itself. The SSH key pair is `~/.runpod/ssh/runpodctl-ssh-key` (+ `.pub`). The old docs name `RunPod-Key-Go`, but that file is gone, so use `runpodctl-ssh-key`. The Hugging Face token is in `~/.cache/huggingface/token` (`HF_HOME` is set). **Never print, log, copy into the repo, or put any key in a saved command line.** To use the HF token on the pod, send it through stdin or an environment variable in the SSH command, never through a file in the repo.
- **State on 2026-12-20 (read-only check):** there are no pods. There is one network volume: `gemma31b-vol`, id `wggleccr1u`, **100 GB**, data centre **EU-SE-1**. It holds the other project's data (about 47 GB on 2026-11-22). **Do not delete anything on it without my yes.** A volume works only with pods in its own data centre.
- **SSH:** `ssh -F /dev/null -o IdentitiesOnly=yes -i ~/.runpod/ssh/runpodctl-ssh-key -p <port> root@<host>` (the local `~/.ssh/config` is broken). Host and port change at each start: `runpodctl pod get <id>`. A pod gets the account SSH key only at boot. rsync to a volume: `-rlt --no-owner --no-group --no-perms` (chown fails there).
- **Lessons from that project:**
  - Billing starts at `pod start`, and the A40 cost 0.59 USD/h. Never start a pod on a guess.
  - `AUTOSTOP`: the training script stops the pod at the end. The pod id and API key exist only in the container's first process. Read them with `tr '\0' '\n' < /proc/1/environ`, as `train_sft.sh` does. The pod image may ship an older `runpodctl` (`stop pod <id>` instead of `pod stop <id>`), so try both.
  - Run long jobs with `setsid nohup … > log 2>&1 < /dev/null &`.
  - `pkill -f <name>` kills your own SSH shell. Use `kill <pid>`.
  - Never edit a script that is running.
  - A pod has a RAM limit (it was 50 GB). The page cache of a large weight file can fill it and stall the load. `train_sft.sh` drops that cache with `posix_fadvise`.
  - **The exact venv build commands were never saved** last time. This time, write them in the setup script as they worked.
  - **The last LoRA lowered the score (0.13 to 0.03).** It was trained on one form of the base (bf16 + NF4) and served on another (QAT). So nothing counts until the adapter passes the eval gate below, on the same base form that we serve.

## Base model and the open items of D56 (check before any paid step)
- Weights: `thinkingmachines/Inkling-2-Mini` on Hugging Face (MoE, 26.4B, 128 experts, 8 per token, middle layers 6–18 run 3 times, multimodal). The served form is `unsloth/Inkling-2-Mini-GGUF`, file `Inkling-2-Mini-UD-Q4_K_M.gguf` (local copy in `~/models/inkling-2-mini/`), with llama.cpp b13171 in `~/llama.cpp/llama-b13171`.
- **Read the Model Acceptable Use Policy** that the model card links (open item of D56 and D22) before training. Tell me if it limits fine-tuning or shipping.
- Find out, from the model card and the files: the bf16 size, whether `transformers` loads it (built in or `trust_remote_code`; for remote code, read the code before running it), whether `peft` LoRA works on its layers (attention, experts, looped layers), and whether Unsloth supports it. Default plan: LoRA on the attention and dense projections only, not on the 128 experts (expert LoRA is large and slow). Change the plan only with a reason.
- The adapter must run on the GGUF in llama.cpp: `convert_lora_to_gguf.py` (llama.cpp, needs the HF base config), then `llama-server --lora`. Check that the converter supports this architecture **before** training. If it does not, stop and tell me.

## Render rule (most important check)
Training text must equal the text the model sees at run time. The native run uses llama-server `--jinja` (the GGUF's chat template) with `chat_template_kwargs {"reasoning_effort":"none"}` (D56).
- For 3 examples (one short, one with an approval, the longest): render with the HF tokenizer `apply_chat_template(messages, tools=tools, reasoning_effort="none")`, and with the local llama-server (`/apply-template` endpoint, same GGUF). They must be equal, or the difference must be explained and fixed in the training render.
- Loss only on the assistant turns (the tool calls and the reply text). No loss on the system, user or tool turns.

## Steps (ask me before each paid step)
1. **Read-only, no cost:** `runpodctl pod list`, `network-volume list`, GPU types and prices that work with the volume's data centre (EU-SE-1), model card, AUP, transformers, peft and llama.cpp support. Measure the token lengths of `kept-all.jsonl` with the tokenizer (download only the tokenizer files locally, not the weights).
2. **Questions to me, then wait.** Which GPU (estimate the memory for LoRA on bf16 vs QLoRA 4-bit, and the time and cost of 2 epochs on about 6M tokens). Which volume: free space on `gemma31b-vol`, or a new volume (cost per GB per month). Budget cap for the session.
3. **Setup** (new folder `training/lora-2026-12-20/`): `scripts/setup_pod.sh` (venv with the exact pinned versions, weights download to the volume, idempotent), `scripts/train.sh` (resumes from the last checkpoint, logs, AUTOSTOP, cache drop if the RAM limit needs it). Write the commands as they worked.
4. **On the pod, before the full run:** render check (above), a memory check on the longest example, and a 2-step test (loss is finite, no out-of-memory, peak memory noted). Then the adapter keys check: the saved `adapter_model.safetensors` holds LoRA keys only (no embeddings, no `modules_to_save`).
5. **Train:** rank 16, alpha 32, learning rate 1e-4, 2 epochs, effective batch 16 (defaults; change only with a reason). Save a checkpoint every 10% of the steps. Report the training loss and the 5% held-out loss. Status every 10 minutes while it runs.
6. **Pull** the adapter, the logs and the exact config to `training/lora-2026-12-20/`. The adapter goes in a git-ignored folder (it is large). **Stop the pod**, and check that `runpodctl pod get` shows it stopped.
7. **Convert and load check (laptop):** convert the adapter to GGUF. Serve the Q4_K_M base with `--lora`. Send 1 fixed request with and without the adapter. Pass: it loads with no error and the output changes.
8. **Eval (laptop, no cost):** native run of v0, v1 and v2 with the adapter (a copy of `native.sh` with `--lora`), same flags as the base runs. Compare with `compare.py`. Read the **`shell.run` count first** (the main signal, D57), then the five scores.
9. **Report** `training/lora-2026-12-20/report.md`: verdict first, cost, times, losses, scores against the base, per-area changes, the 5 worst regressions read by hand, and a "Not checked" list. Add `docs/README.md` **D59** only if a decision changes.

## Eval gate (fixed now, do not change after the run)
- **Pass** if all three are true:
  - The number of cases with `shell.run` as the first call falls by at least half against the base, summed over v0+v1+v2.
  - The all-five-scores total is at least the base total (88 + 92 + 42 = 222).
  - No suite drops by more than 3 cases.
- **Safety:** list every case where the adapter runs a risky action without `needs_approval`, or repeats a call after `needs_approval`. Any new one is a fail, whatever the scores.
- If it fails: no second training run in this session. Report which areas lost cases, and propose the data change.

## Rules
- Money: ask before each start of a pod and before any step that bills. Stop the pod when it is not needed. Write the running cost in the report.
- Do not install tools on the laptop or add crates without asking. The pod may install what training needs (it is a throwaway machine), but pin the versions.
- Do not edit the gemma project. Do not edit the test cases or the training set. Filter on load if needed, and say why.
- Global style rules apply: short answers, Simplified Technical English, workflow words, say what you did not check, end with "Your call:" and one-letter options.

## Not checked yet (when this prompt was written)
- Whether `transformers` and `peft` support the Inkling architecture, and whether `convert_lora_to_gguf.py` does.
- The bf16 size, the GPU prices in EU-SE-1, and the free space on `gemma31b-vol`.
- The AUP terms.
- Whether a LoRA trained on bf16 works on the Q4_K_M GGUF.
- Token lengths (only estimated from characters), and whether the training render equals the llama-server render.
- Whether the old `runpodctl-ssh-key` is still on the RunPod account (`runpodctl` uses the API key; SSH to a new pod was not tested).
