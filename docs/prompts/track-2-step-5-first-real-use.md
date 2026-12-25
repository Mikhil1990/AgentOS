# Prompt: first real use of the browser, email and calendar

You continue Track 2 of AgentOS in `~/Desktop/Files/AgentOS` (branch `fedora-dev-host`) on the PC `bluefin`: the daily-use app. Browser, email and calendar are built (D75 to D78). So far they ran only with test pages, test mail and test calendars in a container. **Your job now: bring them into real use on my PC, one after the other, and fix what real use shows.**

## Read first

1. `docs/README.md`: D55, D61 to D78, and "Next steps". The next free number is D79.
2. `docs/prompts/track-2-step-4-build.md`: the rules and wishes for the four parts. They still hold.
3. `docs/prompts/track-2-daily-app.md`: the general rules.
4. Your memories for this project, above all `track2-step4-browser-email-calendar`, `firefox-flatpak-test-safety`, `wide-file-tests-memory-limit`, `apps-free-open-source` and `capture-everything-daily-app`.
5. The code in `crates/agentd/src/` (see the table below).

## State on 2026-12-25, after a restart of the PC (check it again)

| Item | State |
|---|---|
| Git | `0f0fd0b` committed and pushed. Not in git: `docs/prompts/after-request-queue-2.md` (out of date), this prompt, and the `training/data-gen-*` folders (mine, leave them alone) |
| Installed | The same version as `0f0fd0b`. The service starts when the window needs it, so `inactive` before that is normal |
| Browser | On (`browser:` in `~/.config/agentos/config.yaml`). **Never opened on my real screen yet** |
| Email, calendar | Programs are in `~/.local/share/agentos/`, but both are off: the settings do not name them, and there are no account files |
| History | Empty: no request was ever made in the installed app |
| Backup of the version before | `~/.local/share/agentos-backup-before-d78` (programs, settings, history, service file) |

## How the code works

| Piece | File |
|---|---|
| Action list (`READS`, `ALL`, `Has`, `offered`), reading actions, handles | `actions.rs` |
| Browser: own Firefox, tabs, elements, blocked addresses | `browser.rs` |
| Email: search, read, draft, send | `mail.rs`; HTML mail as text: `html.rs` |
| Calendar: find, add, delete | `calendar.rs`; local times: `clock.rs` |
| Runs Himalaya, Calendula and agent-browser with limits | `tool.rs` |
| Changes and undo (`Plan`, `Op`, `Undo`) | `changes.rs` |
| Question, yes or no, history | `aside.rs`, `approval.rs`, `crates/question` |
| Model loop, plain words, app-only changes to the action texts (`vocab()`) | `agent.rs` |
| Settings | `config.rs`, `config.example.yaml` (it has an example for a mail account) |

## Ask me first, in one message

Ask these together, then start with step 1, which does not need the answers.

1. **Email:** which provider? The way to log in depends on it.
2. **May mail text be kept in the history on this PC?** Everything is recorded (D63). Email stays off until `record_mail: true` is set, and that needs my clear yes. If I say no, first build a way to leave mail text out. It is in three places: the result of a call, the prompt of each later turn (`turns.body`), and the question before sending.
3. **Calendar:** a new local one only on this PC, or my online calendar? Which service?
4. **Web search (`web.find`):** a) a search page in the AgentOS browser: nothing new to install, but the search site sees my words; b) SearXNG on this PC: open source, one more service; c) leave it out.

## Step 1: the browser on my real screen

- Tell me before a window opens, and let me make the first request myself (Super+J, for example "Open https://example.com and tell me what it says").
- Look at: does the window come to the front or does GNOME only announce it; does my normal Firefox stay untouched beside it; is a login still there after the service was restarted; what happens when I close the window myself; does the question window appear above it.
- Real pages are longer and messier than the test pages. Try a news page, a shop, a page with a cookie banner and a long article. Read only, without login and without buying. Note the time and what the model gets wrong.
- Known limits: WebRTC does not go through the block for the home network, and a proxy of the system is replaced by our rule file.

## Step 2: email with the real account

- Before you build: find out how the provider lets other programs log in (app password, or a token that expires). Read its current help page; do not answer from memory. Himalaya takes a password or a token from a command.
- **The password goes into the system keyring** (`secret-tool` is installed), typed by me into my own terminal. Never ask for it in the chat, never write it into a file, the record or a command that you run.
- Make `~/.config/agentos/himalaya.toml` with mode 600 from the example in `config.example.yaml`. Some providers save a sent copy themselves; then leave `message.send.save-copy` out, or there are two copies.
- Order: 1) check the login; 2) list and read; 3) check that a mail I name stays unread after reading; 4) a draft and its undo; 5) one mail **to my own address**, sent after my yes. Nothing goes to other people.
- Not tested yet: a very large mailbox (speed, the limit of 60 s), odd folder names, login with a token.

## Step 3: calendar

- Local: a folder for Calendula, and tell me plainly that GNOME Calendar will not show these events (check whether that is true).
- Online: the same rules for the password as above. Begin with reading. Then one test event that I agree to, and take it out again. Do not touch an event with guests: the service may tell them.
- Compare the hours of a few real events with what my own calendar program shows, also a whole-day event and a repeated one. A wrong hour is worse than no answer.
- If I want it: delete one single day of a repeated event. Now all days go, and the question says so.

## Step 4: web search

Only what I chose in question 4. Search words leave the PC, so decide when it asks and write that down. Ask before any new program, with its licence.

## Known weak points of the model

| Seen | What to watch |
|---|---|
| "Next Monday" on a Friday became the Monday after that | The question shows weekday and date; is that enough? |
| It did not notice that 31 November does not exist | The service refuses such days when an event is added, but the answer to a question can still be odd |
| It says "I'm on my way" for "I am coming" in a draft | Read drafts before sending |

Write down new ones with the exact words of the request. They are useful for training data later, but do not change test cases or training data now.

## Testing

| What | How |
|---|---|
| Unit tests | In the folder `crates/agentd`, three parts at the same time: `edit_tests`, `convert_tests`, and the rest with `--skip`. They need `XDG_DATA_HOME=/var/tmp/agentos-step2/xdg` and `AGENTOS_CONVERTERS=/var/tmp/agentos-step3/root`. 120 tests pass; those with real tools skip themselves when the tools are not named |
| Mail and calendar with the real tools, test IMAP and SMTP servers, no network | `/var/tmp/agentos-step7/t.sh` (7 tests, 1 minute at most) |
| Real Firefox in a container | `cd /var/tmp/agentos-step6; N=23 ./c.sh 'bash real3.sh full the_real_browser'` |
| Real model in a container | `cd /var/tmp/agentos-step6/e2e; ./go.sh last.py` (12 requests, 3 to 4 minutes; it uses the release programs, so build them first). More requests: `part1.py`, `part2.py`, `part34.py` |

- `t.sh` and `real3.sh` name the test program with its build folder (`e4cda49a27ccb253`). If that folder changes after a build, change it there too.
- **Never have `XDG_DATA_HOME` set when you call podman:** it then uses another, empty image store.
- Images: `agentos-web:45`, `agentos-pim:45`, `agentos-step5:45`; network `agentos-web`. `/var/tmp` may be cleaned; then build the test material again.
- The window crate cannot be built directly on this PC; use `scripts/build-window.sh`.
- Firefox tests: always with `--profile`. Without it, my normal profile opens. That happened once.

## Rules

- Act on my real browser, mail and calendar only in the steps above, only as far as I said yes, and read before you change. Everything else is tested in the container.
- No key, password, address, mail text or history goes into the repo, the chat or a file outside my home. The repo is public. Never open `docs/runpod-keys.local.md`.
- agent-browser, Himalaya and Calendula are agreed. Ask before any other tool or crate, with its licence and why. Apps must be open source and cost nothing extra.
- Commit or push only when I ask. Ask before you install a new version; before that, back up as in `~/.local/share/agentos-backup-before-d78`, and check that no request runs and no question is open.
- In the last session I let you decide everything. That was for that session only. Stop for my OK after each step.
- Do not change test cases, `training/vocab/` or old data.
- Stop only programs that you started.
- Run tests on files, pages or mails of strangers with a memory limit: `systemd-run --user --scope -p MemoryMax=1500M -p MemorySwapMax=0 …`.
- New decisions go into `docs/README.md` from D79. If a session ends in the middle, write down what is open.
- Simple English, short answers, tables. One short line for each status. Say what was not checked. End questions with "Your call:" and lettered options, your pick first.

## Not part of this

`web.download`, bookmarks, contacts, chat, meeting invitations, training data, and the wide test in `docs/wide-test/` (it comes later and has its own open questions).
