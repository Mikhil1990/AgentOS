# Track 2, step 2: file changes, approval, history, undo

You continue Track 2 of AgentOS: the daily-use app on this Fedora machine. Step 1 (read only) is built, checked and installed. **Your job: step 2 (file changes), in one test folder only. Then report and stop for my OK.** Do not start step 3.

## Read first

1. `docs/prompts/track-2-daily-app.md`: section "Step 2" and the rules. All rules hold, above all: never run a changing action on my real files, never open `docs/runpod-keys.local.md`, no new shipped crate or host tool without asking, do not change test cases or old data, commit or push only when I ask.
2. `docs/README.md`, D62 to D69. The next free number is D70.
3. `training/vocab/04-approval-policy.md`, and `01` for the file actions.
4. Your memories for this project.
5. The code: `crates/agentd/`, `crates/window/`, `crates/core/`, and the file actions and undo in `crates/harness/src/backend.rs`.

Nothing is committed. Other uncommitted changes in the repo are mine: leave them alone.

## Before you start

1. Ask me for the results of the desktop checks if I have not given them: does Super+J open the window fast, and does a second press bring it to the front?
2. Ask me which folder is the test folder.
3. **Propose the approval design and get my OK before you build it.** Any program that runs as my user can call the service over D-Bus, so an approval must not be something another program can give. One idea: the service starts the approval window itself and talks to it over a private pipe. Say what it still does not protect against.

## Points from step 1 that matter here

- Remove the read-only line `READ_ONLY` in `agent.rs` (D67).
- The approval question shows full paths for **every** resource argument. `with_paths` in `actions.rs` handles only `file` and `folder`.
- A call whose result was taken out of the prompt may be made again (D67). That must apply to read actions only: a change must never run twice because of it.
- A call cut at the length limit is never run. Keep it so for changes.
- A window that is closed during a request and opened again does not show that request. An open approval must not be lost this way.
- Deny follows D35: the model must not try another way.

- Requests now wait in a queue, and several programs can have requests at once (D68, D69). An approval must belong to one request and to the program that asked. The time limit (`max_seconds`) must not count the time in which a request waits for my answer.

## How to test without touching my record or the real service

- Run a private D-Bus, a virtual screen and a test service. Container image `agentos-w2:45`: `dbus-daemon` with its socket in a mounted folder, then `Xvfb`, then `sway` with `WLR_BACKENDS=x11`. Real mouse clicks work there with `xdotool`.
- Start the service on the host with `DBUS_SESSION_BUS_ADDRESS`, `XDG_DATA_HOME` and `XDG_STATE_HOME` pointing into a temporary folder. Stop it and its `llama-server` by PID.
- The PC suspends after 15 idle minutes: use `systemd-inhibit` for long runs.
- Unit tests: `cargo test -p agentd` (24 pass). If you change `crates/core`, run the harness replay of all cases.

## Report

A table of checks with pass or fail, what you changed, and what you did not check. Then stop for my OK.
