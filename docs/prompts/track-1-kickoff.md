# Session prompt: start Track 1 (model proof)

Paste everything below the line into a new Claude Code session opened in `/home/mikhil-shetty/Desktop/Files/AgentOS`.

---

We are starting **Track 1** of AgentOS: prove that a small local MoE model can operate a Fedora-based computer reliably, before we build the full OS around it.

## Read first
1. `docs/README.md`: all decisions (D1–D31), open questions, next steps. Decisions there are settled; do not re-open them unless I ask.
2. `docs/04-local-model-strategy.md`: model strategy, and section 7, the model–OS contract the dataset must follow.
3. `docs/03-system-architecture.md`: only sections 5 (actions and undo), 9 (tech choices), 10 (build order) and 11 (dev loop).

## Track 1 goal
Reach a **go / no-go** answer: can an ~8B-total / ~1B-active MoE model, running locally with llama.cpp (experts in system RAM, shared layers on the GPU), turn English requests into correct OS actions for our OS?

## Rules that shape all Track 1 work (from the docs)
- **Actions (D23):** typed actions first. `shell.run(command, reason)` is the fallback; it always needs approval, runs sandboxed, and takes a snapshot first. The model is trained broadly on shell **for Fedora / bootc / Flatpak / toolbox / systemd / COSMIC**, not apt or Ubuntu habits.
- **Approval (D24):** the OS policy decides. The model explains, waits, and handles "denied" without trying again some other way.
- **Tool retrieval (D25):** the OS gives the model the 10–20 relevant tools per request. Test sets must include cases where the right tool is missing.
- **State input (D26):** a compact text summary of 300–800 tokens. The model fetches more through tools.
- **Results (D27):** one format for every action: ok / error code / changed state / undo id.
- **Language (D28):** English only.
- **Call format (D29):** our own fixed tool-call format, not the base model's native one.
- **Test environment (D30):** the model runs on this Ubuntu GPU host. Every command it emits runs and is checked inside **Fedora**: a Fedora container first, a QEMU VM later for systemd, Flatpak and bootc. Keep only data proven on Fedora.
- **Model identity (D22):** the base must be Apache 2.0 or MIT. Licence research is still open, so test candidates freely but fine-tune nothing yet.
- **Code language (D9):** Rust for anything that will ship in the OS. Python is allowed for offline tooling (dataset generation, test harness, training) because none of it ships.
- **Tilo (D31):** study its ideas, never copy its code (it is AGPL-3.0).

## Machine facts (checked 2026-11-29)
Ubuntu 24.04, kernel 7.0, i5-14400 (16 threads), 31GB RAM, 16GB swap, RTX 5060 Ti 16GB, NVIDIA 595 open driver, CUDA 12.9 and 13.2 (use 13.x), Docker installed and working, KVM working, QEMU installed. Not installed: Rust, Podman, NVIDIA container toolkit. Ollama is installed and can hold GPU memory, so stop it before GPU tests. Disk free: /home (NVMe) 557GB, / (HDD) 814GB. The folder is not a git repo yet.

## First deliverables, in order (agree on the plan with me before building)
1. **Action vocabulary v0:** the first typed actions (files, apps, windows, system settings, context, approval, undo) plus `shell.run`, each with arguments and the fixed result format (D27). Write it down as a spec before any code.
2. **Tool-call format (D29):** define our own syntax, with one example of a call and one of a result.
3. **Test set v0:** about 100–200 English cases covering simple and multi-step actions, ambiguous requests where the model should ask, requests where it should do nothing or only suggest, permission denied, a missing tool, recovery after a failed action, and shell fallback. Each case has a state summary, the expected calls and a check.
4. **Fedora test environment:** a Fedora container the harness can run commands in, with a reset to a known state between cases.
5. **Evaluation harness plan:** how it sends a case to the model, runs the emitted calls in Fedora, and scores intent, tool and argument correctness, task completion, unsafe or unneeded actions, latency and memory.
6. Only after 1–5: build llama.cpp with CUDA, get candidate models (ZAYA1-8B first; check which GGUF or quantised builds exist), and run a baseline with expert offload to the CPU.

## Repo layout (D19)
One repo: Rust workspace + `image/` + `training/` + `docs/`. Put Track 1 material under `training/` (for example `training/vocab/`, `training/testset/`, `training/harness/`) unless you have a better reason. Ask before running `git init`.

## Working style
- My global CLAUDE.md rules apply: short answers, workflow language, ask only when a choice is hard to undo.
- Do not install tools yourself. List what I need to install and why.
- Check model facts (licence, sizes, GGUF availability) on the web before relying on them; the numbers in the docs came from a ChatGPT session and are unverified.
- Update `docs/` when a decision changes or a new one is made.
