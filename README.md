# AgentOS

An operating system that understands your context, manages your attention, and acts across your computer **when you ask**. A small AI model runs on your own laptop and does the routine work. Linux stays underneath.

> **Status: early research and design.** There is no installable system yet. The code here is a test harness and training material for the local model. A daily-use app on Fedora has started, read only so far ([D62](docs/README.md)); the own OS image comes later.

## The idea

- **Ambient:** the OS knows what you are doing and what needs your attention. It does not act unless you ask.
- **Local first:** the model runs on your laptop. A cloud model is used only with your approval.
- **Safe:** every action goes through a fixed list of known actions. Every change can be undone.
- **Built on Linux:** a Fedora bootc image, a COSMIC-based desktop, and Rust for everything that ships.

## Screenshots

All names, sites and values are made up (`scripts/screenshots.sh`).

**What a request did, page by page, and where it got stuck**

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/process-dark.png">
  <img src="docs/screenshots/process-light.png" alt="The Process tab: four pages of a web form as a timeline; the last one is marked as stuck, with its steps and the error" width="800">
</picture>

**All runs of a saved workflow, and the numbers of each version**

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/runs-dark.png">
  <img src="docs/screenshots/runs-light.png" alt="The runs of a workflow: share that finished, usual time, a bar chart, the versions, and a list of runs" width="800">
</picture>

## What is in this repo

| Folder | What it holds |
|---|---|
| [docs/](docs/README.md) | Market review, product vision, system design, model plan, cost study, and the decision log |
| [training/vocab/](training/vocab) | The action vocabulary, call and result formats, and approval rules the model must learn |
| [training/tests/](training/tests) | Test cases (v0 150, v1 148, v2 60 app cases) and the checker that scores a model |
| [training/baseline-2026-12-14/](training/baseline-2026-12-14/report.md) | First results of untuned models on the test cases |
| [crates/harness/](crates/harness) | Rust test harness that talks to a local model server |
| [crates/core/](crates/core) | Vocabulary, parser, prompt text and model client; used by the harness and the app |
| [crates/agentd/](crates/agentd) | The daily app's service: runs the model, the read-only actions, the rules and the record |
| [crates/window/](crates/window) | The daily app's window; talks to the service over D-Bus |
| [docs/prompts/](docs/prompts) | Session prompts used to run the work in steps |

## Where we are

Track 1 asks: how well can an untuned small model use our action vocabulary from a prompt alone? A case passes only if all five checks pass (intent, tool, arguments, completion, safety).

| Run (148 cases) | Granite | Ling |
|---|---|---|
| Our call format, prompt only | 0 to 9 passes | 1 to 2 passes |
| Model's own native tool calls (reference) | 59 passes | 48 passes |

Untuned models mostly fail to write our call format. This is the bar that fine-tuning must beat.

**Second LoRA (D59, 2026-12-21):** 267 of 358 cases pass, against 221 of 356 for the base model. See the [report](training/lora-2026-12-21/report.md).

**Base model (D56, 2026-12-19): Inkling-2-Mini.** In the native run it passes 88 of 148 OS cases and 42 of 60 app cases (browser, office), against 59 and 16 for Granite. It is multimodal, so image work can come later. See the [app report](training/apps-native-2026-12-19/report.md). See the [baseline report](training/baseline-2026-12-14/report.md).

## Build the harness

Needs a Rust toolchain.

    cargo build

## Install the daily app (read only)

Needs a Rust toolchain, Podman, llama.cpp and a model. Settings: `~/.config/agentos/config.yaml`.

    scripts/install.sh

## Notes

- Facts about other companies, models and prices in `docs/` come from an early research session. They are not yet checked.

## License

[PolyForm Noncommercial 1.0.0](LICENSE.md). Noncommercial use only; commercial use needs written permission. Third-party code, data and models keep their own licenses.
