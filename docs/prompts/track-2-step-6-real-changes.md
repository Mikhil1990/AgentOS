# Prompt: real changes in mail and calendar

You continue Track 2 of AgentOS in `~/Desktop/Files/AgentOS` (branch `fedora-dev-host`) on the PC `bluefin`: the daily-use app. Browser, web search, Gmail and Google Calendar are on, and **reading** works for real. **Your job now: make the changes work for real too (event, draft, sending), one at a time, and fix what shows up.**

## Read first

1. `docs/README.md`: D55, D61 to D82, and "Next steps". The next free number is D83.
2. `docs/prompts/track-2-step-5-first-real-use.md`: the step before this one. Its code table and test table still hold, but not its state table.
3. Your memories for this project, above all `track2-step4-browser-email-calendar`, `minimum-gpu-rule`, `goal-low-memory-first`, `firefox-flatpak-test-safety`, `wide-file-tests-memory-limit`, `apps-free-open-source` and `capture-everything-daily-app`.

## State on 2026-12-25, about 13:40 (check it again)

| Item | State |
|---|---|
| Git | Last commit `0f0fd0b`, pushed. **All of D79, D81 and D82 is not committed.** New files: `crates/agentd/src/search.rs`, `scripts/get-searxng.sh`, `scripts/google-token.sh`. `docs/prompts/after-request-queue-2.md` is out of date. The `training/` folders that are not in git are mine, leave them alone |
| Installed | The same code as in the folder. Backup of the version before: `~/.local/share/agentos-backup-before-d82` |
| On | Browser, web search (SearXNG), email, calendar, `record_mail: true`, `ipv4_only: true`, all in `~/.config/agentos/config.yaml` |
| Login | I signed in to Google in GNOME's Online Accounts. The script `google-token` prints a short-lived token. There is no password. `himalaya.toml` and `calendula.toml` in `~/.config/agentos/` hold my address: do not show them |
| My yes | Email may be used, and mail text may be kept in the history on this PC |

## What was checked for real

| Works | Not checked yet |
|---|---|
| Pages on the real screen, web search with a question first | Clicking and typing on a real site; closing the browser window by hand; handing a page to my own browser |
| Calendar: the hours of 53 events are the same as at Google | A repeated event (there was none); **any change** |
| Mail: unread mail stays unread after reading; the newest unread mails are found | Draft, undo, sending; HTML-only mails; whether Gmail keeps the sent copy itself (`save-copy = false` relies on it) |

## Step 1: adding an event fails (cause known)

I asked for a test event and pressed Allow. It failed, and **no event was made**. The record of the call says:

`calendar-default-missing: No default calendar found, name one with -k <CALENDAR-ID> or set calendar.default`

- `calendar_do` in `crates/agentd/src/calendar.rs` calls `event add` without `-k`, and `~/.config/agentos/calendula.toml` names no `calendar.default`. The tests did not find it because their settings have a default.
- Quick way: `calendar.default` in that file. Google's name `primary` should mean the main calendar; try it with a read first (`event list -k primary`).
- Also do this in the code: a missing default must be found **before** the question, when the change is planned, and not after my yes. The hint must say what is missing; now it says only "It did not work". With one writable calendar, take that one. If there are several, the question should name the calendar. Add a test with settings that have no default.
- `ipv4_only`, deleting and undo were never tested with Google changes. After `event add` the service reads the event back and compares the hours. Check that this works with Google's answer.
- See `trouble()` in `mail.rs`: other unknown errors also end as "It did not work".

## Step 2: the changes, one at a time

| No. | Request | Then check |
|---|---|---|
| 1 | Add the event "AgentOS test" on 30 December, 15:00 to 15:15, no guests | Hour and calendar at Google |
| 2 | Undo it | It is gone |
| 3 | Add it again, then delete it with `calendar.delete` | It is gone, and only this one |
| 4 | A draft to my own address, subject "AgentOS test" | It is in Gmail's drafts, once |
| 5 | Undo the draft | It is gone from the drafts |
| 6 | One mail to my own address | It arrived once, and there is one sent copy |

- **Tell me before each one** that a window will come and what it will ask. In the last session I saw only one window, because the first change failed and the next request was still running. A window comes 45 to 60 seconds after the request. Wait for the end of one change before you send the next. Do not run a script that sends several.
- You may send the requests yourself; I press Allow or Don't allow. Never answer the question window for me.
- At the end, look that nothing named "AgentOS test" is left in the calendar or the drafts.
- Look in the history (`~/.local/share/agentos/history.db`, read only) for the full error text of a failed call: `calls.result_full`. Do not print private content.

## Step 3: smaller open points

1. After the last small edit in `main.rs` (`stop_when_quiet` at the start) only the main unit tests were run. Run the edit, convert, mail and Firefox tests again.
2. The real-model tests (`last.py`, `part5.py`, `part6.py`) were not run since SearXNG and the mail changes. Run them again.
3. Optional, ask me: delete one single day of a repeated event. Now all days go, and the question says so.
4. Optional, ask me: Swiggy's official service for assistants (`mcp.swiggy.com`). Real orders need their approval.
5. Before AgentOS goes to customers: check the terms of the sites that SearXNG asks.

## Known weak points of the model

| Request | What went wrong |
|---|---|
| "tell me the three cheapest cables on the page with their prices" (Flipkart) | It read only the first part of a long page |
| "name and price of the first cable that is not an advertisement" (Amazon) | It skipped far down the page and took a later one |
| A page that answers 403 | In 1 test it offered my own browser in words and did not call the action |
| Earlier ones | "Next Monday", 31 November, "I'm on my way" for "I am coming" |

Write down new ones with the exact words. Do not change test cases or training data now.

## Testing

As in the step 5 prompt, and:

| What | How |
|---|---|
| Unit tests | All together 138 at the end of the last session |
| A request in the installed app without showing private content | `python3 /var/tmp/agentos-step8/quiet.py "request" seconds` prints actions, their arguments (an address or search words can be in them), times and counts, but no content. It is a real request on my real data |
| Real model in a container | `/var/tmp/agentos-step6/e2e/go.sh` now loads the model with the least GPU memory (D80) |

- If the build folder of the test program changes, change its name in `t.sh` and `real3.sh`.
- **Never have `XDG_DATA_HOME` set when you call podman.**
- Firefox tests: always with `--profile`.
- Split slow commands into parts of about 1 minute, side by side, but run every test.

## Rules

- **Least memory first; speed is not a concern.** Run models with the least GPU memory (D80).
- Act on my real browser, mail and calendar only in the steps above, and read before you change. Nothing goes to other people. Do not touch an event with guests. A wrong hour is worse than no answer. Everything else is tested in the container.
- No key, password, token, address, mail text or history goes into the repo, the chat or a file outside my home. The repo is public. Never open `docs/runpod-keys.local.md`.
- agent-browser, Himalaya, Calendula and SearXNG are agreed. Ask before any other tool or crate, with its licence and why. Apps must be open source and cost nothing extra.
- No disguise for the browser, and no solving of picture tests.
- Commit or push only when I ask. Ask before you install a new version; before that, make a backup like `~/.local/share/agentos-backup-before-d82`, and check that no request runs and no question is open.
- Stop for my OK after each step.
- Do not change test cases, `training/vocab/` or old data. Stop only programs that you started.
- Run tests on files, pages or mails of strangers with a memory limit: `systemd-run --user --scope -p MemoryMax=1500M -p MemorySwapMax=0 …`.
- New decisions go into `docs/README.md` from D83. If a session ends in the middle, write down what is open.
- Simple English, short answers, tables. One short line for each status. Say what was not checked. End questions with "Your call:" and lettered options, your pick first.

## Ask me first

One question, then start with step 1: may you commit the work of D79 to D82 now? It exists only on this PC.

## Not part of this

`web.download`, bookmarks, contacts, chat, meeting invitations, training data, and the wide test in `docs/wide-test/`.
