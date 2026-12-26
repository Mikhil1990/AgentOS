# 03 — System Architecture

## 1. Core principle

**The LLM is not the kernel.** The LLM interprets and proposes. Deterministic OS services validate, enforce and execute. The model never gets unrestricted root access. Every privileged operation goes through a deterministic policy-enforcement service.

## 2. Layers

```
+--------------------------------------------------------------+
| 1. Adaptive UX       desktop, voice, natural language,        |
|                      agent activity view, direct manipulation |
+--------------------------------------------------------------+
| 2. OS Intelligence   local MoE LLM: intent, context, planning |
|    + Context layer / Attention engine                         |
+--------------------------------------------------------------+
| 3. Agent Kernel      identity, permissions, scheduling,       |
|    Services          lifecycle, communication, resources      |
+--------------------------------------------------------------+
| 4. App & Computer    native app APIs, accessibility, GUI      |
|    Interface         fallback, filesystem, terminal, browser  |
+--------------------------------------------------------------+
| 5. Deterministic     typed commands, sandbox, policy,         |
|    execution         verification, rollback, audit            |
+--------------------------------------------------------------+
| 6. Linux kernel / hardware (CPU, GPU, RAM, storage, network)  |
+--------------------------------------------------------------+
          <-->  Cloud escalation (optional): larger models,
                heavy jobs, long-running / parallel agents
```

Ambient OS view of the same stack:

| Layer | Responsibility |
|---|---|
| Context layer | Understand user, apps, files, projects, history |
| Attention engine | Decide what is worth surfacing |
| Adaptive interface | Change workspace to match current intent |
| Local assistant | Understand requests, fetch context, plan simple tasks |
| Execution runtime | Run requested actions safely |
| Cloud intelligence | Complex reasoning when local is not enough |

## 3. Computer State Graph

The hardest part is not the LLM. It is making the whole computer state understandable and controllable.

The OS keeps a continuously updated, structured model of:
- apps and their state,
- files and their relationships,
- running processes,
- agent tasks and pending approvals,
- user activity and preferences,
- permissions,
- hardware resources,
- changes and history.

```
Computer State
├── Applications (browser, IDE, spreadsheet, ...)
├── Files (active projects, recent documents)
├── Processes (CPU, memory)
├── Agents (running tasks, pending approvals)
└── User context (active work, preferences)
```

The model **queries this state** instead of taking screenshots or scanning the whole machine again. This cuts inference cost, latency and screenshots. It is also the base for the Personal Context Graph in [02-product-vision.md](02-product-vision.md).

## 4. Agent-native app interface

Today an agent loops: screenshot → find button → click → wait → screenshot → check. That is slow.

Instead, each app exposes a machine-readable interface. GUI stays as a fallback.

```text
Application: Excel
Actions:     read_sheet(sheet_id), write_cell(sheet_id, cell, value),
             create_chart(data_range), export(format)
State:       workbook_version, active_sheet, pending_changes
Permissions: read: allowed, write: approval_required, delete: denied
```

Preferred order for acting on apps: native OS APIs, D-Bus, MCP, accessibility trees, CLI → GUI automation (screenshots) only when nothing else works. Do not require every app to be rewritten; support normal Linux apps, browsers and terminals too.

## 5. Transactional actions

Every action has: **preconditions → expected outcome → execution → verification → rollback or recovery.**

Example: not "click Save" but "save this document, verify the result, restore the previous version if validation fails."

### Declarative system changes (idea borrowed from NixOS)

Instead of letting the model run `sudo apt install libreoffice`, the agent submits a request:

```yaml
system_change:
  application: libreoffice
  state: installed
  requested_by: agent_123
  permissions: [install_application]
  rollback: true
```

The OS then: validates → checks permissions → applies → records the transaction → allows rollback.

### How undo works (decided)

```
Action ─► journal entry in SQLite (who, what, state before) ─┬─ system change ─► new bootc image; roll back = boot old image
                                                             └─ file change   ─► btrfs snapshot before risky action; restore file
```

## 6. Agents as OS citizens

Should agents be apps, processes or users? Answer: a mix.
- Agents have their own identities, like users.
- Agents run as isolated processes.
- Agent tasks are managed like jobs.
- Agents reach apps through capability-based interfaces.
- Agents share only explicitly authorised workspace state.

This gives OS-level security instead of trusting an agent framework.

Multi-agent shared workspace: shared filesystem and app state, file locking and transactions, ownership of each change, version history, rollback, permissions.

## 7. Local / cloud execution scheduler

The OS knows its resources (for example 32GB RAM, 16GB GPU, CPU, storage, network) and routes each task by cost, latency, privacy and complexity.

| Task | Where |
|---|---|
| Find and organise files | Local |
| Summarise a PDF | Local small LLM |
| Run a coding agent | Local or cloud |
| Five parallel browser agents | Cloud or isolated local envs |
| Heavy engineering model | Cloud GPU |

Also research: moving model workloads between CPU, GPU and RAM; quantised model loading; memory-aware scheduling; expert-aware memory placement for MoE (see [04-local-model-strategy.md](04-local-model-strategy.md)).

## 8. OS base: Linux kernel, own distro image from day one

**Timing changed by README D62:** the image is still the goal, but it is built after the daily-use app works on the Fedora host. Decided in review (see README D1–D2). The chat's "Ubuntu first, own distro later" plan is **dropped**: it builds the system twice.

| Option | Verdict |
|---|---|
| Own kernel | Rejected. Years of rebuilding what Linux has. |
| App on top of an existing distro | Rejected. Host OS controls the experience; later migration repeats the work. |
| **Own distro image on the Linux kernel** | **Chosen.** Real bootable OS from day one. |

Base: **Fedora bootc**. The OS is built from a Containerfile as an OCI image. Updates swap the whole image atomically, and the old image stays bootable for rollback.

Rejected bases: NixOS (strong declarative model, but hard to learn and its own packaging world), Ubuntu Core (snap-centric, weak desktop), Ubuntu + own tooling (no atomic update or rollback out of the box).

The NixOS idea of declarative system changes (section 5) is kept as a design pattern, not as the base.

GPU: NVIDIA open kernel module (595 series, the one on the dev machine) + CUDA from NVIDIA's Fedora repo, built into the image. Own driver build pipeline later.

Architecture: x86_64 now. The image pipeline must be able to add aarch64 later with a config change.

## 9. Tech choices

| Component | Choice |
|---|---|
| Kernel | Linux (from Fedora) |
| Distro base | Fedora bootc image |
| Language | Rust for everything shipped. Python only for offline training, never shipped. |
| OS services | systemd |
| Agent identity | One Linux user per agent, run as a systemd service |
| Agent isolation | Linux users + namespaces; Podman for sandboxed jobs |
| Security | polkit, Landlock, seccomp |
| Service IPC | D-Bus via zbus, polkit for permission checks |
| Model tool interface | MCP |
| App integration | System APIs, D-Bus, MCP, accessibility, CLI first; GUI automation last |
| Local inference | llama.cpp embedded in a Rust service |
| Model placement | Experts on CPU / system RAM, shared layers on GPU (unified memory later uses the same split) |
| Local model | Fine-tuned MoE — finalized on **Inkling-2-Mini** and **Qwen4-35B-A3B** (model-agnostic config; see [04-local-model-strategy.md](04-local-model-strategy.md)) |
| State / context store | SQLite (rusqlite): node/edge tables + full-text search |
| Undo | bootc rollback + btrfs snapshots + SQLite action journal |
| First interface | Normal libcosmic window on the current desktop (README D62) |
| Everyday apps | See README D61: open source, run by command or API; converters inside the OS |
| Desktop | COSMIC components + own Rust shell apps (libcosmic, Wayland layer-shell). No compositor fork unless blocked. |
| Cloud | Local by default; cloud only with user approval |

## 10. Build order

Changed by README D62: AgentOS first runs as an app plus background services on the Fedora host. The own OS image comes last. The services and the interface carry over into it.

```
Track 1 (model): dataset ─► harness ─► LoRA ─► go / no-go
                                  │ model service, parser, policy, file actions are reused
                                  ▼
Track 2 (daily app): 0 measure ─► 1 window + model service (read only) ─► 2 file changes + undo ─► daily use
                                                                                   │
                     own OS image ◄─ 5 learn from failures ◄─ 4 browser, email ◄─ 3 documents + converters
```

| Step | Deliverable | Status |
|---|---|---|
| T1 | OS action vocabulary + test dataset, evaluation harness, base model and LoRA runs, finalized local models (**Inkling-2-Mini** & **Qwen4-35B-A3B**) | Built (D56–D59) |
| 0 | Speed and memory of the model with normal apps open (~3 GB VRAM with CPU-offloaded experts, D80) | Done |
| 1 | Interface window, model service, live state summary, request queue; read-only actions | Built (D64–D69, D72) |
| 2 | Action service: file changes, approval window, history, undo, folders on demand | Built (D70, D73, D90) |
| 3 | Documents and spreadsheets: reading, editing, converters, and loss checks | Built (D71, D74) |
| 4 | Browser & multi-page form learning, email, calendar, Personal Data Vault, optional Claude teacher & saved workflows, Process tab & run history, workflow editor & "Run" form | Built (D75–D109) |
| 5 | Workflow editor & one-click runner, live pause/recovery for stuck runs (`ui-plan.md` parts 3–4), and using daily-use records (D63) for next training data | In progress |
| Later | Own Fedora bootc image with NVIDIA driver and COSMIC, one Linux user per agent, attention cards, Context Graph, execution scheduler, hardware budget profiles, aarch64 image, own NVIDIA driver build, own file manager (README D51), own smart glasses (README D50) | Planned |

### Daily app (current)

```
┌──────────────────────┐  D-Bus   ┌──────────────────────────────────┐  HTTP   ┌──────────────────────────┐
│ Window (Rust,        │ ───────► │ Agent service (Rust)             │ ──────► │ Local model server       │
│ libcosmic)           │ ◄─────── │ policy, approvals, vault,        │ ◄────── │ Inkling-2-Mini /         │
│ requests, Process,   │  events  │ workflows, history, undo, state  │         │ Qwen4-35B-A3B (agnostic) │
│ runs, workflows      │          └───────────────┬──────────────────┘         └──────────────────────────┘
└──────────────────────┘                          ├─► files, docs & sheets, browser & forms, email, calendar
                                                  └─► optional cloud teacher (opt-in, per-item approval)
```

The model only proposes. The agent service decides, runs and records. The window never runs an action itself.

## 11. Dev loop

```
Code (Rust, on the Fedora host) ─► unit tests + test container ─► run in a test folder ─► daily use on the host
                                                                          later ─► bootc image ─► VM ─► real boot
```

Dev host: Bluefin (Fedora 45, GNOME on Wayland, btrfs; README D60), i5-14400 (16 threads), 31GB RAM, RTX 5060 Ti 16GB. Podman is present. Buy the 500GB SSD only when README D21 is met.

Tests run with no resource limits ("dev-full") for now. Later add cgroup budget profiles (for example 32GB RAM + 8GB GPU) to see how cheaper machines behave.

## 12. Where the moat is

1. An agent-aware model of computer state.
2. A specialised small model that understands OS operations.
3. A secure, transactional execution environment.
4. A smart local/cloud resource scheduler.

The model will become replaceable. OS integration, state management, reliable execution and the app ecosystem are harder to copy.
