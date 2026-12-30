# Track 2, step 3: documents and converters

You continue Track 2 of AgentOS: the daily-use app on this Fedora machine. Step 1 (read only) and step 2 (file changes with approval, history and undo, D70) are built and installed. **Your job: step 3 (documents and converters), in the test folder only. Then report and stop for my OK.**

## Read first

1. `docs/prompts/track-2-daily-app.md`: section "Step 3" and the rules. All rules hold, above all: never run a changing action on my real files, never open `docs/runpod-keys.local.md`, no new shipped crate or host tool without asking, do not change test cases or old data, commit or push only when I ask.
2. `docs/README.md`: D31, D55, D61, D62 to D70 and anything newer. Use the next free number for a new decision.
3. `training/vocab/01-action-vocabulary.md`: `docs.*` and `sheets.*`. `04-approval-policy.md`.
4. Your memories for this project.
5. The code: `crates/agentd/src/changes.rs` (plan, apply, undo), `approval.rs`, `actions.rs`, `agent.rs`.

Check first: `git status`, other running sessions, and whether someone else is changing `crates/`. If so, tell me and wait.

## Before you build, ask me

1. **How to get the converters.** On 2026-12-24 Pandoc, Typst and LibreOffice were not installed on the host; only `pdftotext` was. The earlier converter test ran elsewhere. Compare: a container image, Flatpak, brew, `rpm-ostree`. Say for each: start time, disk space, licence, and whether the converter can be cut off from the network and from other files.
2. **Word and Excel files from other people: must they open?** The plan assumes yes.
3. **Which actions first?** Proposal: read office files with `files.read`, then `docs.create` and `docs.export`; `docs.edit`, `docs.write`, `docs.set` and `sheets.*` after that.
4. Which about 20 files are the test set? Make or download free ones; do not take my own files without asking.

Then show me the design in at most 20 lines and wait for my OK.

## What to build on

- Every change goes through `Plan`: `plan` checks and describes, the question shows it, the plan is made again after the yes, `apply` does it and returns the undo. A new action is a new `Op`. It must fit this, or it has no approval and no undo.
- The question must show what a person can judge: for an edit the old and the new text, for an export both full paths.
- Never replace the original with a converted file. Keep it, and export under a new name; nothing is overwritten.
- `tool()` in `changes.rs` runs a host program with a clean environment and a time limit. A converter reads files from strangers: run it without network, with only the file it needs, no macros, and a limit for time and size.
- Pandoc and LibreOffice run as separate programs (D31: no GPL or AGPL code in our binaries).

## The check that nothing was lost

Compare headings, paragraphs, lists, tables with their header rows, links, images and footnotes before and after. If something is missing, tell the user and keep the original as the main file. Known faults are in the table of `track-2-daily-app.md`, step 3. The check must find both table faults listed there; test that first.

## Known gaps from step 2

- The model picked the wrong change for "undo the last change" in 3 of 3 tries (it often takes `u1`). The question shows which one. The likely fix is training data.
- Old versions in `~/.local/share/agentos/old-versions` are never cleaned up. Documents are larger, so propose a limit.
- One question blocks all other requests (`request-queue-2.md`). Do not work on it at the same time: both change `agent.rs`.
- Open until I report them: Super+J on the real desktop, whether the question window comes to the front on GNOME, light mode.

## How to test

- Unit tests: `cargo test -p agentd` (45 pass). Full disk: `scripts/test-full-disk.sh`. If you change `crates/core`, run the harness replay of all cases.
- End to end: `/var/tmp/agentos-step2/e2e` (if it is still there): `./go.sh part1.py` runs the service, both windows, a private D-Bus, a virtual screen, real clicks and a scripted model in one container without network or my files. `./real.sh` does it with the real model behind the shared lock. Else see "How to test" in `track-2-step-2.md`.
- The PC suspends after 15 idle minutes: use `systemd-inhibit` for long runs.

## Report

A table of checks with pass or fail, one table with the about 20 files and what each conversion lost, what you changed, and what you did not check. Update `docs/README.md`. Do not install it before I say so. Then stop for my OK.
