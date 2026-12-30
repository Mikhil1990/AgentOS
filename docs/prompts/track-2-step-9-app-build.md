# Prompt: build the next version of the app

You continue Track 2 of AgentOS in `~/Desktop/Files/AgentOS` (branch `fedora-dev-host`): the daily-use app. **The goal:** AgentOS is the one place where I work; Claude does a new kind of task once, asks me when something is unclear, and the local model repeats it. **Your job:** build the approved plan `docs/app-plan.md` (D86), one part at a time, and stop for my OK after each part.

**Start with the first part that is not done.** See "Progress" at the end.

## Read first

1. `docs/app-plan.md`, all of it. It is approved; do not plan again.
2. `docs/README.md`: D16, D61, D63, D70, D72, D75 to D86.
3. My memories for this project, above all `goal-claude-teaches-workflows`, `no-manual-setup`, `goal-low-memory-first`, `minimum-gpu-rule`, `capture-everything-daily-app`, `wide-test-plan` (no scripted answers as results), `firefox-flatpak-test-safety`, `wide-file-tests-memory-limit`, `feedback-short-status`.
4. The code of the part you build. Entry points:

| Part | File |
|---|---|
| Loop of both models, `ask`, results (`work`, `settle`, `Open`) | `crates/agentd/src/agent.rs` |
| Requests that step aside, question windows (`Hub`, `Desk`) | `crates/agentd/src/aside.rs`, `approval.rs`, `crates/question/src/main.rs` |
| Queue, record | `crates/agentd/src/queue.rs`, `record.rs` |
| Claude, workflows | `crates/agentd/src/claude.rs`, `workflows.rs` |
| D-Bus | `crates/agentd/src/main.rs`, `crates/window/src/service.rs` |
| Window (libcosmic) | `crates/window/src/main.rs` |

## State on 2026-12-25 (check it again)

- Git: last commit `e26ba5a` (D85), pushed. Not committed: `docs/app-plan.md`, the D86 row and the changed "Next steps" in `docs/README.md`, this prompt, and the prompts of steps 7 (job applications) and 8. `docs/prompts/after-request-queue-2.md` is out of date.
- Installed: D85, the same programs as in `target/` that day. Backup of the version before: `~/.local/share/agentos-backup-before-d85`.
- On in my settings: browser, web search, email, calendar, Claude. Files may be changed only in one test folder.
- I have not used "Ask Claude" for real yet.

## I decided this already; do not ask again

| Topic | Decision |
|---|---|
| Private areas | Claude may see real data, but each result is shown to me and needs my yes first |
| Order of teaching | Documents and sheets, email, web browser, then calendar |
| Main screen | Sidebar |
| My answers | I choose for each one: "Ask me each time" (preset) or "Always use this answer" |
| Folders | AgentOS or Claude asks for a folder when it needs one; I only say yes or no |
| Claude logs | The local model may read what Claude did in AgentOS and Claude Code. Normal chats of Claude Desktop were not found as readable files, so they are left out |
| "Ask Claude" | It stays |

## The parts

Files, tests and "done when" for each part are in the table "Parts, in order" of `docs/app-plan.md`.

| # | Part | Take care |
|---|---|---|
| 1 | Questions during a run | An answer must go back to the **same** model. An answer never counts as an approval. The window can close and open meanwhile |
| 2 | New window | First measure the memory of the present window, and check whether libcosmic's sidebar can hold the list of requests. Show me pictures of every state, light and dark |
| 3 | Better workflows | Old workflow files must still open. The service asks the saved questions, not the model |
| 4 | Folders by asking | The folder question comes from the service, in the question window |
| 5 | Teaching documents and sheets | Test the exact text that goes to Claude: nothing private without a yes |
| 6 | Teaching email | Test servers only |
| 7 | Teaching the web browser | Begins with a trial: can the app tell that a site is signed in? |
| 8 | Claude logs | Made-up logs in tests. Never put my logs into the repo or the chat |
| 9 | Teaching the calendar | Test calendar only |

**After each part:** run the tests, look at the screenshots yourself, update "Progress" below, and show me a short table: what works, what was measured, what was not checked. Then wait for my OK. If a part fails its "done when", say so and suggest one way on; do not go to the next part.

## Tests

- `cargo test -p agentd`. The window and the question window are built with `scripts/build-window.sh`.
- `/var/tmp/agentos-step9/win-go.sh`: the window with real web and real Claude in a container, about 1 minute, without the local model. Screenshots go to `out/`. It clicks at fixed places (`win.py`), so change those when the window changes. It sends a harmless question to Claude with my account; that is fine a few times.
- `/var/tmp/agentos-step9/go.sh compare2.py`: the whole chain with the local model, about 8 minutes. Run it in the background, and not while a request of my installed app runs.
- `win-go.sh` and `go.sh` use the release programs in `target/`, so build them first.
- If the folder is gone, build it again from `/var/tmp/agentos-step6/e2e`.
- The present tests answer an `ask` with a second `Ask` call. From part 1 on they need `Answer`.
- Tests with office files run under a hard memory limit (`systemd-run --user --scope -p MemoryMax=… -p MemorySwapMax=0`).
- Do not use my installed app, my browser profile, my accounts or my real history for tests. Only made-up data goes to Claude in tests.

## Rules

- **Commit, push and install only after my yes**, each time. Before an install: check that no request runs, and make a backup.
- Must not get weaker: approvals only in the window that the service starts (D70); Claude only after a click (D16); everything is recorded (D63); password, code and card fields stay closed (D76).
- Least memory before speed, least GPU memory (D80), open source and no extra cost for customers, Claude stays optional (D61). No new shipped crate or host tool without asking me.
- The repo is public: no names, mails, history, logs, or screenshots with private data.
- Never open `docs/runpod-keys.local.md`. The `training/` folders that are not in git are mine; leave them alone.
- Simple English, short answers, tables where they help. Say what was not checked. Status during long runs: one short line.
- Write what was built into `docs/README.md` with the next free D number (D87 or later).

## Progress

| Part | State |
|---|---|
| 1 | Built and tested on 2026-12-25 (D87). Accepted by the owner, committed and installed the same day |
| 2 | Built and tested on 2026-12-25 (D88). Accepted by the owner, committed and installed the same day |
| 3 | Built and tested on 2026-12-25 (D89). Accepted by the owner, committed and installed the same day |
| 4 | Built and tested on 2026-12-25 (D90). Accepted by the owner, committed and installed the same day |
| 5 | Built and tested on 2026-12-25 (D91). Accepted by the owner, committed and installed the same day |
| 6 | Built and tested on 2026-12-25 (D92). Accepted by the owner, committed and installed the same day |
| 7 to 9 | Not started |
