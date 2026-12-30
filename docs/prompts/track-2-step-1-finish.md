# Track 2, step 1: finish the checks and hand over

You continue Track 2 of AgentOS: the daily-use app on this Fedora machine. **The code of step 1 (read only) is written and installed. Your job: run the open checks below, fix what they show, report, and stop for my OK.** Do not start step 2 (file changes).

## Read first

1. `docs/prompts/track-2-daily-app.md`: goal, steps and rules. **All its rules still hold**, above all: never run a changing action on my real files, never open `docs/runpod-keys.local.md`, no new shipped crate or host tool without asking, do not change test cases or old data, commit or push only when I ask.
2. `docs/README.md`, D62 to D66: the decisions behind this app. The next free number is D67.
3. Your memories for this project.
4. The code: `crates/agentd/` (service), `crates/window/` (window), `crates/core/` (shared with the harness), `scripts/install.sh`.

Nothing is committed. Other uncommitted changes in the repo are mine: leave them alone.

## What exists

- **Installed for my user:** `~/.local/bin/agentos` and `agentos-agentd`, the systemd user unit `agentos-agentd`, a D-Bus start file, a menu entry, and the shortcut **Super+J** (Super+A belongs to GNOME). `scripts/install.sh` builds and installs again; `--remove` takes it off.
- **Settings:** `~/.config/agentos/config.yaml`. **Record:** `~/.local/share/agentos/history.db`. **Model log:** `~/.local/state/agentos/llama-server.log`.
- The model needs 13.5 GB of GPU memory, so only one model server can run at a time.

## Already checked

| Check | Result |
|---|---|
| Harness after the code move | 358 of 358 replays pass; outputs differ only in live values (time, CPU, memory, disk) |
| 12 model cases | 10 pass; `calendar-find-002` and `files-find-003` fail, as in step 0 |
| Unit tests | 13 in `agentd`, 2 in `core` pass: `..`, symlink, swapped file, secrets, record |
| Real requests to the service | All 10 kinds tried got a usable answer after the fixes, 7 to 18 s each; first step 3 to 5 s, about 9 s when the model must load first |
| Blocked files | Made-up secret file and a path outside the folders: refused |
| Cancel | Escape in the window stops the generation (seen in the server log) |
| Quiet time | The model unloads (tested with 1 minute), and stopping the service also stops the model server |
| Recorded request sent again | The recorded body is sent unchanged. In the last test 4 of 5 replies had the same call; the fifth differed in wording |
| 35 read-only cases, one run each | 25 pass with `shell.run` in the list, 21 without (D66) |
| Window, on a virtual screen in a container | Appears in 30 to 120 ms; steps, typing while it works, marks and notes work by keyboard |

## Open: do these

1. **On my real GNOME desktop:** does it open in under 0.5 s, does Super+J work, and does pressing it again bring the open window to the front? Tell me before a window appears on my screen, or ask me to press the key.
2. **Mouse clicks** on Ask, Stop, Good, Wrong and Show steps. My virtual mouse did not reach the window, so clicks are untested.
3. **Window cases never tried:** an `ask` question answered in the window, and "Ask something else"; the service killed while the window is open; the window closed during a request and opened again; a long answer that must scroll; two requests in a row; light mode.
4. **Small drawing fault:** a few pixels of the spinner stay on the screen after it is gone. Find out if it is only the virtual screen.
5. **Prompt above 8,000 tokens:** old results are replaced by one line (`clear_old` in `agent.rs`). Never tried with the real model. Make one long request and see if it still answers well.
6. **Known weak answers.** Fix them only if it is small and general; never by special rules for these sentences:
   - Asked to delete a file, it first asks "Should I delete it?" and only after "yes" says that it cannot.
   - Asked for images on the Desktop, it says they are "all inside project folders", though some lie in a plain folder.

Run only the checks that a change can affect again. If you change `crates/core`, run the harness replay of all cases again.

## How to test

- **Use a test instance, so my real record stays clean.** Stop the service (`systemctl --user stop agentos-agentd`), then start `agentos-agentd CONFIG` with `XDG_DATA_HOME` and `XDG_STATE_HOME` set to a temporary folder. Only one instance can hold the D-Bus name. Stop yours, and its `llama-server`, by PID when you are done: outside systemd the model server survives the service.
- For a test of a blocked file, make up a file in a temporary folder and add that folder to the test config.
- Helpers of the last session, if they still exist, are in `/tmp/claude-1000/s/401086663920/scratchpad/`: `ask.py` (sends one request over D-Bus; run it with `/usr/bin/python3`), `replay.py`, `run-x.sh` and `x/` (window on a virtual sway screen with screenshots; image `agentos-w2:45`), `step0/m.py` (model cases), `ref/run.sh` (harness replay).
- Take screenshots only of the virtual screen, not of my desktop.

## Report

A table with each open check, pass or fail, and the time where it matters; what you changed; what you did not check. Then **stop for my OK**. One point to raise for step 2: any program that runs as my user can call the service over D-Bus, so an approval must not be something another program can give.
