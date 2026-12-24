# Request queue, part 2: requests that wait, and locks

You continue AgentOS: the daily-use app on this Fedora machine. The request queue is built and tested (D68, D69). **Your job: close the last two gaps below, so that many sessions and apps can send requests at once without a lost change or a long wait.**

**Start only when Track 2, step 2 (file changes and approval) is finished.** Both change `crates/agentd/src/agent.rs` and `main.rs`, and gap 1 needs the approval from step 2. Check first: `git status`, the times of the files in `crates/`, and other running sessions. If someone is changing this code, tell me and wait.

## Read first

1. `docs/README.md`: D62 to D69 and anything newer. Use the next free number for a new decision.
2. `docs/prompts/track-2-daily-app.md`: the rules. All of them hold, above all: never run a changing action on my real files, no new shipped crate or host tool without asking, commit or push only when I ask.
3. `docs/wide-test/plan.md`: the apps that will send requests later.
4. Code: `crates/agentd/src/queue.rs`, `main.rs`, `agent.rs`, `llama.rs`, `record.rs`, and `crates/window/src/main.rs`.
5. Your memories for this project.

## What works today

| Part | State |
|---|---|
| Many requests, one runs at a time | Works. 50 may wait per program; more are refused with a clear error |
| Programs take turns, an answer to a question goes first | Works |
| Two services share the one model that fits on the graphics card | Works, through a lock file |
| Flood: 330 requests from 6 programs | 301 accepted, 29 refused, service memory about 9 MB |
| Model server killed during a request | That request fails, the next one starts a new server and is answered |
| Agent thread crashes | The service ends, so that systemd can start it again |

## Gaps to close

1. **A waiting request must not block the others.** One thread runs the model, the actions and all waiting. When a request waits for my approval, or for a slow app, everyone waits. Wanted: such a request steps aside, others use the model, and it goes on when the answer is there.
2. **Two requests must not change the same thing at once.** This becomes possible with gap 1. Wanted: a lock for each file, document or app account. Reading may go on in parallel where it is safe. No deadlock: say how you avoid it. Undo must still fit the right change.

Done already (D69): memory check, pause after a failed load, time limit, the window first, a limit for all programs, `scripts/with-model.sh`, and "Send again" after a restart. Keep them working.

Not part of this: a cloud queue, a message broker (Redis or similar), several computers, a second model. One user and one graphics card do not need them.

## How to work

1. Read the code and tell me in at most 20 lines: the design for both gaps, what changes in the D-Bus interface and in the record, and the risks. **Stop for my OK.**
2. Then build one gap at a time, each with its tests. Keep it small: no new crate if the standard library can do it.
3. Do not break: the window's D-Bus calls, old history files, the harness scores, and the rule that a changing action never runs twice.

## Tests

- **Without the model** (fast): stepping aside, locks, order. Use a fake model server that gives fixed answers.
- **With the model** (short): two programs, one waiting for approval while the other gets its answer.
- **Crash tests:** service killed while a change runs or while a request waits for approval, and a program that disappears.
- Use a private D-Bus and temporary folders, never my real record. The section "How to test" in `docs/prompts/track-2-step-2.md` says how. Start the container with `--pid=host`, or the record cannot name the program that asked. Stop the service **and** its `llama-server` by PID, or the lock stays taken.
- Keep each test run to about a minute.

## Report

A table with each gap: done or not, how it was tested, and the result. Then what you did not check. Update `docs/README.md`. Do not install it before I say so.
