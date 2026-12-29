<p align="center">
  <img src="docs/assets/hero-banner.svg" alt="AgentOS — Ambient, local-first personal operating system" width="100%">
</p>

<p align="center">
  <img src="docs/assets/owl.png" alt="The AgentOS owl, a small white and blue-grey robot with glowing eyes" width="220">
</p>

<h1 align="center">AgentOS</h1>

<p align="center">
  <strong>An ambient, local-first operating system that understands your context, manages your attention, and acts across your computer — only when you ask.</strong>
</p>

<p align="center">
  <img alt="Status" src="https://img.shields.io/badge/status-active%20daily--use%20app-0F766E?style=flat-square">
  <img alt="Platform" src="https://img.shields.io/badge/platform-Linux%20(Fedora)-334155?style=flat-square">
  <img alt="Local AI" src="https://img.shields.io/badge/local%20models-Inkling--2--Mini%20%7C%20Qwen4--35B--A3B-0F766E?style=flat-square">
  <img alt="License" src="https://img.shields.io/badge/license-PolyForm%20Noncommercial%201.0.0-475569?style=flat-square">
</p>

---

AgentOS is built around a simple idea: **your computer should help you get real work done without taking away your privacy, your budget, or your control.**

Instead of sending every task to expensive cloud services or letting an AI click blindly across your screen, AgentOS runs a fast, efficient AI model directly on your own laptop — while Linux stays underneath and every action requires your approval.

> **Current status:** The daily-use desktop application is actively running on Fedora Linux — handling files, documents, spreadsheets, web browsing, multi-page forms, email, calendar, personal data vaulting, and reusable workflows. The standalone bootable OS image comes next.

---

## Core Principles

- **Ambient, never intrusive:** Designed to understand your ongoing work and surface what matters, while acting **only when you ask**.
- **Local-first by default:** Routine thinking and daily tasks run on your own laptop. Optional cloud assistance is used only when you explicitly click for it — and private information is never shared without your per-item approval.
- **Human-in-the-loop safety:** AI proposes; the system decides. Every real-world change shows you exact details before running, and changes are tracked so you can undo them.
- **Teach once, run locally:** Have a stronger cloud assistant walk through a complex task once, turn it into a reusable workflow, and let your local model run it privately from then on.
- **Built on Linux:** Powered by Linux and Fedora underneath, designed to grow from a daily-use desktop app into a complete, atomic personal operating system.

---

## Architecture Overview

AgentOS is organized into clear, independent layers so that **intelligence never bypasses safety**. Even if an AI model makes a mistake, the system guardrails stay firmly in control.

<p align="center">
  <img src="docs/assets/architecture-overview.svg" alt="AgentOS High-Level Architecture Overview" width="100%">
</p>

1. **Your Workspace** — One calm desktop application where you ask for what you need in plain language, answer clarifying questions mid-task, watch progress step by step, manage reusable workflows, and store personal details you don't want to repeat.
2. **Trust, Safety & Control** — A deterministic layer between the AI and your computer. It enforces folder and app permissions, asks for your explicit approval before making changes or sharing anything with the cloud, protects sensitive fields (passwords, payment info, declarations), and keeps a complete history with Undo.
3. **Intelligence (Local First, Cloud Optional)** — Your laptop runs a local Mixture-of-Experts (MoE) model by default so everyday tasks stay private, fast, and free. When you face a brand-new or complex task, you can optionally invite a cloud teacher to solve it once and save the steps as a local workflow.
4. **Everyday Tools & Apps** — Connects directly to the tools you already use — files, documents, spreadsheets, web pages and long forms, email, and calendar — through structured actions rather than fragile guesswork.
5. **Linux Foundation** — Built on Fedora and Linux for reliable hardware support, strong isolation, and a path toward a dedicated, rollback-capable operating system image.

---

## How It Works

<p align="center">
  <img src="docs/assets/how-it-works.svg" alt="How a Request Works in AgentOS" width="100%">
</p>

1. **You Ask** — Type a request in plain English or launch a saved workflow.
2. **Plan & Clarify** — If anything is ambiguous or missing, AgentOS pauses and asks you directly with quick choices before moving forward.
3. **You Approve** — Before editing a file, sending an email, submitting a form, or sharing private text with a cloud model, a dedicated approval prompt shows you the exact details.
4. **Safe Execution** — Approved steps run with built-in verification and automatic backups, so you can step back if something doesn't look right.
5. **Track & Reuse** — Every run is recorded in a visual timeline showing what happened, what got stuck, and how to improve it next time.

---

## What AgentOS Can Do Today

| Area | Capabilities |
|---|---|
| **Files & Folders** | Search, read, organize, edit, archive, and restore files — with folder access granted on demand and full Undo history. |
| **Documents & Spreadsheets** | Create, edit, and convert documents and spreadsheets while checking for formatting loss and preserving formulas. |
| **Web & Long Forms** | Browse pages, search the web, fill multi-page web forms, learn page layouts automatically, and resume interrupted runs without double-submitting. |
| **Email & Calendar** | Search and read email without marking messages read, compose and send drafts after review, check schedules, and manage calendar events with conflict warnings. |
| **Personal Data Vault** | Store frequently used personal details once and reuse them across forms; sensitive values stay hidden from AI models and require per-site approval. |
| **Teach Once, Run Locally** | Optionally ask a cloud teacher to handle a new workflow once, automatically strip private details, and replay the workflow locally with version tracking. |
| **Live Process & Run History** | Follow every step page by page in real time, see exactly where and why a run stopped, and compare success rates across workflow versions. |

---

## Finalized Local Models

AgentOS is **model-agnostic** — models are selected through configuration, never hardcoded into the experience. After extensive evaluation on real OS and app workflows, we have finalized on two local-first Mixture-of-Experts (MoE) models designed to run comfortably on consumer laptops with minimal GPU memory:

| Model | Role & Strengths | Footprint |
|---|---|---|
| **Inkling-2-Mini** | Primary fine-tuned local model (26.4B total / ~3.1B active per token, multimodal). Strong structured action accuracy — fine-tuned adapter passes **267 of 358** benchmark cases (up from 221 base). | Low GPU VRAM (~3–4 GB) with experts in system RAM |
| **Qwen4-35B-A3B** | High-speed local model option (35B total / 3B active per token). Roughly **2.8× faster** token generation in local laptop tests at a comparable GPU memory footprint. | Low GPU VRAM (~3–4 GB) with experts in system RAM |

Both models keep routine daily work **100% local and private**, leaving the rest of your laptop's GPU and memory free for your regular apps. Cloud escalation remains strictly opt-in.

---

## Screenshots

All names, websites, and values shown below are synthetic demo data.

**Home — ask for something, run a workflow again, and see how the assistant is doing**

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/home-dark.png">
  <img src="docs/screenshots/home-light.png" alt="The first screen: a sky with the request box and the assistant as a face, the areas around it, three workflows to run again, and examples" width="820">
</picture>

**Process timeline — see every page and step of a run, and exactly where it got stuck**

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/process-dark.png">
  <img src="docs/screenshots/process-light.png" alt="The Process tab: the six pages of a web form as marks on a line, the fourth one marked as stuck, and below it each page with its steps and the error" width="820">
</picture>

**A run that is stuck waits for you — tell it what to do, let Claude do one page, or do that part yourself**

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/stuck-dark.png">
  <img src="docs/screenshots/stuck-light.png" alt="A run that is stuck at the fourth page of a web form: the error, a text field with the button Tell it what to do, and the buttons Let Claude do this part and I did it myself, go on" width="820">
</picture>

**Workflow run history — track completion rates, timing, and performance across versions**

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/runs-dark.png">
  <img src="docs/screenshots/runs-light.png" alt="The runs of a workflow: share that finished, usual time, a bar chart, the versions, and a list of runs" width="820">
</picture>

**Workflow list — every saved workflow with its state, last run, and completion rate**

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/workflows-dark.png">
  <img src="docs/screenshots/workflows-light.png" alt="Workflows as cards with the states new, checked, not finished, paused and not right, and buttons to run and edit them" width="820">
</picture>

**Workflow steps — what it does from top to bottom in plain words; press a step to change it, or + to add one**

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/steps-dark.png">
  <img src="docs/screenshots/steps-light.png" alt="A workflow as a line of cards: the request, a question, seven steps with a sign and a sentence each, and the answer" width="820">
</picture>

**Workflow editor — your own instructions for the whole workflow or for a single page of a form**

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/editor-dark.png">
  <img src="docs/screenshots/editor-light.png" alt="The editor of a web form workflow: the request, the questions, and each page of the form on a line, two of them with an own instruction" width="820">
</picture>

**Versions — see what changed and go back at any time**

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/versions-dark.png">
  <img src="docs/screenshots/versions-light.png" alt="The list of versions with the difference between two of them, old and new text marked with minus and plus" width="820">
</picture>

**Run form — start exactly this workflow with its inputs and saved answers**

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/run-dark.png">
  <img src="docs/screenshots/run-light.png" alt="The form that starts a workflow: address, questions with choices, and who does it" width="820">
</picture>

**Settings — the look, the folders, and what the assistant can use**

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/settings-dark.png">
  <img src="docs/screenshots/settings-light.png" alt="The settings: three small pictures of the looks, the folders, the name under mails, and the areas that are switched on" width="820">
</picture>

---

## Roadmap

- **Completed:** Action vocabulary & evaluation harness · Local model selection & fine-tuning (**Inkling-2-Mini** & **Qwen4-35B-A3B**) · Daily-use desktop app on Fedora · Files, documents, spreadsheets, browser & multi-page forms, email, and calendar · Personal Data Vault · Teach-once workflows · Live Process timeline & versioned run history · Workflow editor & one-click workflow runner · Pause and help for a run that is stuck.
- **In Progress:** Real-world validation of forms and daily tasks.
- **Up Next:** Personal Context Graph & Attention Engine · Adaptive desktop surfaces · Standalone bootable Fedora-based OS image.

---

## Getting Started

> **Note:** AgentOS is currently in active daily-use development on Fedora Linux.

### Build from source

Requires a Rust toolchain:

```bash
cargo build
```

### Install the daily-use app (per-user, no root required)

Requires a Rust toolchain, Podman, a local model server (`llama.cpp`), and a local model (**Inkling-2-Mini** or **Qwen4-35B-A3B**). Configuration lives in `~/.config/agentos/config.yaml`.

```bash
scripts/install.sh
```

---

## Documentation

| Document | Description |
|---|---|
| [Project Docs & Decision Log](docs/README.md) | Full project index, open questions, next steps, and complete decision log |
| [Market Landscape](docs/01-market-landscape.md) | Comparison with other agent-native OS and automation approaches |
| [Product Vision](docs/02-product-vision.md) | Ambient OS thesis, attention management, and adaptive desktop concepts |
| [System Architecture](docs/03-system-architecture.md) | Detailed layered architecture, safety model, and build stages |
| [Local Model Strategy](docs/04-local-model-strategy.md) | Model selection (**Inkling-2-Mini** & **Qwen4-35B-A3B**), fine-tuning, and evaluation |
| [Cost & Deployment](docs/05-cost-and-deployment.md) | Local-first vs. cloud economics and hardware footprint |

---

## License

[PolyForm Noncommercial 1.0.0](LICENSE.md). Noncommercial use only; commercial use requires written permission. Third-party code, data, and models retain their respective licenses.
