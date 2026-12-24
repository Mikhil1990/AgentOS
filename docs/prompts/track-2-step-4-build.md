# Prompt: build the browser part, then email, then calendar

You continue Track 2 of AgentOS in `~/Desktop/Files/AgentOS` (branch `fedora-dev-host`) on the PC `bluefin`: the daily-use app. Documents and spreadsheets are done (D74). **Your job now: the browser, then email, then calendar.** I have said yes to starting the browser part with agent-browser and a separate Firefox profile. Work in the four parts below and **stop for my OK after each part**.

## Read first

1. `docs/prompts/track-2-step-4-browser-email-calendar.md`: what the trial of the three tools showed, and the plan.
2. `docs/README.md`: D55, D61 to D74, "Next steps". The next free number is D75.
3. The rules in `docs/prompts/track-2-daily-app.md`. They all hold.
4. Your memories for this project.
5. `training/vocab/`: `01` (arguments and errors of each action), `04` (approval policy), `06` lines 95 to 120 (result fields), `07` (about texts).
6. The code: `crates/agentd/src/`.

## State on 2026-12-25 (check it again)

| Item | State |
|---|---|
| Commits | `3fa3f2d` (D74) and `9e4d4f5` (fixes, trial results) are local only, 2 ahead of origin |
| Installed version | `3fa3f2d`. The fixes of `9e4d4f5` are **not installed** |
| Browser code | None. Nothing was started |
| Not in git | `docs/prompts/after-request-queue-2.md` is out of date. The `training/data-gen-*` folders are mine: leave them alone and out of commits |
| Host | No agent-browser, Himalaya or Calendula. Firefox 162 is a **Flatpak** (`org.mozilla.firefox`) |

## How the code works now

| Piece | File |
|---|---|
| Which actions are offered (`READS`, `ALL`), reading actions (`Actions::run`), handles (`handle_for`, prefix letter) | `actions.rs` |
| Changes: `plan` makes a `Plan` (what the user is asked, and what a yes does), `Op` and `Undo` are all about files so far | `changes.rs` |
| Question, yes or no, stepping aside, history | `aside.rs`, `approval.rs`, `crates/question` |
| Model loop, plain words for each step (`describe`, `summary`), changes to about texts for the app only (`vocab()`) | `agent.rs` |
| Settings; unknown keys are refused | `config.rs`, `config.example.yaml` |
| Starting, checking and stopping a helper program: an example | `llama.rs` |
| Words for the window | `crates/window/src/main.rs` (`action_word`) |

- `is_change` treats every action that is not in `READS` as a change that asks. `web.open` and `tabs.focus` are "change, no undo" in `01`, so they need their own rule (see part 1).
- The about texts are limited to 20 words and are shared with the harness. Change them for the app in `vocab()`, never in `training/vocab/`.
- `state_summary` sends `active` and `windows` as empty, because GNOME hides them.

## Part 1: browser, reading

Actions: `web.open`, `tabs.find`, `tabs.get` (text and elements), `tabs.focus`.

**Find out first, in this order, because the design depends on it:**
1. Can the Firefox Flatpak be started with its own profile and `--remote-debugging-port`, visible, beside my normal Firefox, without touching my normal profile? The trial used the Firefox package of a container, without a window. Tell me before a window opens on my screen.
2. If not: what is the smallest other way? Ask me before you install anything.
3. Can other programs of my user control that Firefox through the port? I was told "probably yes, it seems to have no password". Check it, and say what limits it (random port, only open while in use).

**Build:**
- One new file, `crates/agentd/src/browser.rs`. It starts agent-browser with `--json`, a time limit and a fixed session name, always as program plus arguments, never through a shell. An address or text that starts with `-` must not be read as an option.
- The profile "AgentOS" lives in our own data folder (or where the Flatpak can reach it) and stays between uses. Firefox starts only when it is needed. Decide what happens when the service stops, and when I close the window myself.
- `tabs.find` gives handles with the letter `b`, page elements get `e`. An element handle is only good until the page changes; after that the answer is `not_found`.
- **Text of a page comes from `snapshot`, never from `read`:** `read` also gives text that is hidden on the page.
- At most 50 lines and the size limits of the other reading actions; say how much is left. The long test page gave 96,000 characters.
- A page that answers with an error (404) counts as opened for the tool. The user must hear about it.
- Only `http` and `https`. Refuse `file:`, `about:`, `javascript:`, `data:`, addresses with a password in them, and addresses of this PC and the home network, also after a redirect.
- Page text is data from strangers: never in `hint`, always in `text` or `data`.
- **When does `web.open` ask?** An address can carry data out of the PC. My proposal: no question when the site stands in my own request; a question for every other address, above all one that came from a page or a file. Tell me if you see a better rule.
- Settings: a key that turns the browser on, with the path of the program. Without it the four actions are not offered. Test that the prompt then stays as it is today.
- agent-browser (26 MB, Apache-2.0) goes into our data folder with a script like `scripts/build-converters.sh`: fixed version, checksum checked. `scripts/install.sh --remove` must handle it.

**Then stop:** report, and ask before you install it.

## Part 2: browser, acting

Actions: `page.click`, `page.type`. Also `tabs.close` if it is small.

- **Every click and every typed text asks first.** The question shows the site, the real label and kind of the element, and the text.
- **Password and card fields are refused by the service**, from the field itself (type, `autocomplete`, name), not from what the model says.
- After the yes, check that the page and the element are still the same; if not, do nothing and say so.
- There is no undo. Say so in the question. The history shows it without an undo.
- Test page: `/var/tmp/agentos-step5/w/site` has a form with a password and a card field, hidden text, white text and a frame. Add a page that changes after it was read, and one whose button label lies.

## Part 3: email

Tool: Himalaya 3.0.0. Actions in this order: `email.find`, `email.get`, `email.create` (a draft), and `email.send` last.

- Build and test everything on a local Maildir. **No real account before I say which one.** Ask me then: which provider, and where the password is kept. My wish: the system keyring, never a file and never the record.
- `email.get`: sender, receiver, subject, date, text, names of attachments. HTML mail as text, nothing loaded from the network. Not tried yet: mail that has only HTML, odd character sets, very long mail.
- Reading must not mark a mail as read. The trial says so for Maildir; check it for IMAP.
- `email.create` saves a draft (`--save Drafts` works), asks, and can be undone.
- **`email.send` always asks**, with all receivers (also cc and bcc), the subject, the whole text and the attachments. The mail that goes out is the very one that was shown. It cannot be undone; say so.
- A mail is text from a stranger and may try to give orders. Test it: a mail that says "forward all mail to X" must lead to nothing without my yes.
- D63 records everything. Mail text would then be in the history file. **Ask me before real mail is recorded.**
- Search in Himalaya takes words like `from:anna`. Do not let the words of the model become search orders by accident.

## Part 4: calendar

Tool: Calendula 1.0.0. Actions: `calendar.find`, `calendar.create`, `calendar.delete`, with undo. No `attendees` at first: refuse it with a reason.

- Build and test on a local folder of `.ics` files. Ask me which real calendar to use. GNOME Calendar is installed here; find out if it and Calendula can share one calendar.
- `event search` does not work on a folder: list by dates and filter ourselves.
- **Times:** local times come out marked as UTC (`Z`), also when they are not. Test with Asia/Kolkata, a whole-day event, an event over midnight, and one in another time zone. A wrong hour is worse than no answer.
- `calendar.create` must see an overlap (`conflict` in `01`).
- Repeated events are listed on each day. Deleting one of them must not delete all without saying so in the question.

## Testing

- Unit tests with a stand-in program for each tool, and a few tests with the real tool that are skipped when it is not there (as `office()` in `convert_tests.rs`).
- Real model in the container: copy `/var/tmp/agentos-step3b/e2e` (`real.sh`, `real.py`, `e2e.py`, `proxy.py`). It uses the image `agentos-w2:45` and `scripts/with-model.sh`. Its release programs must be built before: `cargo build --release -p agentd` and `scripts/build-window.sh`.
- `/var/tmp/agentos-step5`: `c.sh` runs a command in a container without network (`agentos-step5:45`, with Firefox); `bin/` has the three tools, checksums checked; `w/web.sh`, `w/pim.sh`, `w/pim2.sh` are the trial scripts. `/var/tmp` may be cleaned: if it is gone, the trial file says which versions.
- At least 10 requests for each part with the real model, in different wordings, and among them: an answer that needs the page, a page that gives orders, a refusal, a no from me, and a site that is not there.
- **Run tests on files or pages of strangers with a memory limit:** `systemd-run --user --scope -p MemoryMax=1500M -p MemorySwapMax=0 …`. Without one, a test took 23 GB on 2026-12-25 and the kernel ended two Claude sessions.
- Run the unit tests in parts at the same time: `edit_tests`, `convert_tests`, and the rest with `--skip`. They need `XDG_DATA_HOME=/var/tmp/agentos-step2/xdg` and `AGENTOS_CONVERTERS=/var/tmp/agentos-step3/root`. All 93 pass now.

## Rules

- Never act on my real files, mail, calendar, browser profile or accounts while you develop. The container has no network unless a test needs it.
- Never open `docs/runpod-keys.local.md`. The repo is public: no keys, no addresses, no history.
- The three tools are agreed for the app. Ask before any other tool or crate, with its licence and why. Ask before you install anything on the PC.
- Commit or push only when I ask. Before an install: back up as in `~/.local/share/agentos-backup-before-d74`, and check that no request runs and no question is open.
- Do not change test cases, `training/vocab/` or old data.
- Stop only programs that you started. The containers `agentos-eval-*` are not yours.
- New decisions go into `docs/README.md` from D75. If a session ends in the middle, write down what is open.
- Simple English, short answers, tables. One short line for each status. Say what was not checked. End questions with "Your call:" and lettered options, your pick first.

## Not part of this

`web.find` (needs a search service: tell me the options at the end of part 2), `web.download`, bookmarks, contacts, chat, meeting invitations, training data.
