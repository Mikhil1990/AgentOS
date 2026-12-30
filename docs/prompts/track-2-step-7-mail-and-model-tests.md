# Prompt: one real mail, then the real-model tests

You continue Track 2 of AgentOS in `~/Desktop/Files/AgentOS` (branch `fedora-dev-host`) on the PC `bluefin`: the daily-use app. Calendar changes and drafts work with my real account. **Your job now: install the mail fix, prove it with one real mail to myself, then run the real-model tests.**

## Read first

1. `docs/README.md`: D55, D61 to D84, and "Next steps". The next free number is D85.
2. `docs/prompts/track-2-step-6-real-changes.md`: its **Rules** and **Testing** still hold, but not its state, step 1 or step 2. The code table is in `docs/prompts/track-2-step-5-first-real-use.md`.
3. Your memories for this project, above all `track2-step4-browser-email-calendar`, `minimum-gpu-rule`, `goal-low-memory-first`, `firefox-flatpak-test-safety`, `wide-file-tests-memory-limit`, `apps-free-open-source` and `capture-everything-daily-app`.

## State on 2026-12-25, about 14:15 (check it again)

| Item | State |
|---|---|
| Git | Last commit `2bc2678` (D79 to D82), pushed. **Not committed:** D83, D84 and this prompt (`calendar.rs`, `mail.rs`, `pim_tests.rs`, `docs/README.md`). `docs/prompts/after-request-queue-2.md` is out of date. The `training/` folders that are not in git are mine, leave them alone |
| Installed | D83 (the calendar fix). **D84 (the mail fix) is built in `target/release`, but not installed.** Only `agentos-agentd` changed, not the window |
| Backup | `~/.local/share/agentos-backup-before-d83` is the version before D83 |
| Tests with D84 | 127 unit tests, 8 mail and calendar tests with the real tools, 2 real Firefox tests: all pass |

| Real change | Result at Google |
|---|---|
| Add an event, undo, add again, delete | Works; hour right, the other events unchanged |
| Draft to myself, undo | Works; the draft goes to the trash |
| One mail to myself | **Failed.** The app said "sent" and Gmail's server accepted it, but it was neither in the inbox nor in "Sent" about 2 minutes later |

**Likely cause, not proven:** the mail had the same Message-ID as its draft. Gmail keeps one mail for each ID, so it probably merged the mail into the draft, which the app then moved to the trash. D84 puts `sent.` in front of the ID when a mail is sent (`own_id` in `crates/agentd/src/mail.rs`).

## Step 1: install and send one mail (I said yes to both)

1. Look first whether the old mail came late (`mlook.py`, see below), and keep its numbers as the start.
2. Check that no request runs and no question is open. Back up to `~/.local/share/agentos-backup-before-d84` (programs, settings, service file, history), then install and restart the service.
3. Tell me that windows will come and what they ask. Then send **one** request: a mail to my own address, subject "AgentOS test", text "This is a test."
4. First comes a window to save the draft, then one to send it. If the assistant asks "Want me to send it now?" in words, answer "Yes, send it." with `same.py`.
5. Check: one mail in the inbox, one copy in "Sent", no draft left. In "All Mail" the same mail can count for both.
6. If it is missing again, **do not send another one.** Find the cause first and tell me. One idea: the draft is deleted right after sending.
7. Write the result into D84 and "Next steps".

My yes covers this one mail. Any further mail needs a new yes. I press Allow or Don't allow; never answer the question window for me.

At the end, tell me which "AgentOS test" mails are left. Two test drafts are in the trash already. Do not delete them yourself.

## Step 2: real-model tests

- `last.py`, `part5.py` and `part6.py` were not run since SearXNG (D82) and the changes in mail and calendar (D83, D84): `cd /var/tmp/agentos-step6/e2e; ./go.sh last.py`. It uses the release programs, so build them first.
- Each run loads the model, so run them one after the other, in the background. Not while a request of the installed app runs.
- Compare with the earlier logs in the same folder. Say what is new and what was wrong before too.

**Result (2026-12-25, 14:40):** `last.py` 12 of 12, `part5.py` 3 of 5, `part6.py` 5 of 6. Logs: `*.d84.log` in the same folder. The failure "a page without text" in `part5.py` is not a fault: since D81 the app offers the own browser for such a page, and the test is older than that. The times of `last.py` and `part5.py` are about twice as long as before, because the model now runs with the least GPU memory (D80).

## Step 3: ask me

1. Commit and push D83, D84 and this prompt?
2. Should "Send a mail to …" go to the send window without the extra question in words? See the weak points. The send window must always come.
3. Delete one single day of a repeated event? Now all days go, and the question says so.
4. Swiggy's official service for assistants (`mcp.swiggy.com`)? Real orders need their approval.

Before AgentOS goes to customers: check the terms of the sites that SearXNG asks.

## Weak points of the model

The list in the step 6 prompt still holds. New:

| Request | What went wrong |
|---|---|
| "Send a mail to (address) with the subject "AgentOS test" and the text "This is a test."" | It saved the draft, then asked in words "Want me to send it now?" instead of calling `email.send`. "Yes, send it." worked. The same again on the second try |
| "Answer Anna that I am coming and bring two cups. Only a draft please." (`last.py`) | It left out `to`, was refused, and then left out `reply_to`. The mail had the right receiver and text, but was no longer linked to Anna's mail (no `In-Reply-To`). The test does not look at this, so it passed. In the two runs before, the link was there |
| "What are the three cheapest cables on …/shop.html ? Give names and prices." (`part5.py`) | Failed in all runs. This time it read only the first part (31 more lines were left) and named prices of 129, 198 and 217; right is 99, 109, 129. It did not say that it had seen only a part |
| "Which cable on …/shop.html is the cheapest?" (`part5.py`) | Right answer, but it also asked for a web search that was not needed |
| "Open …/refuse and tell me what it says" (`part6.py`) | As before: it offers the own browser in words and does not call the action |

Write down new ones with the exact words. Do not change test cases or training data now.

## Check scripts in `/var/tmp/agentos-step8`

They show counts and our test entries, not my address or other mails. `/var/tmp` may be cleaned; then write them again.

| Script | What it does |
|---|---|
| `quiet.py "request" seconds` | Sends a real request in a new conversation; prints actions, times and counts |
| `same.py "text" seconds` | The same, but in the running conversation |
| `mlook.py` | Asks Gmail itself, read only: "AgentOS test" in inbox, drafts, sent, trash. Start it with `PYTHONHASHSEED=1`, so that the ID numbers can be compared |
| `hist.py` | The calls of the last request, with addresses hidden |
| `callook.py`, `calcount.py` | The test event at Google; a fingerprint of all other events of the main calendar |

- My address is in `~/.config/agentos/himalaya.toml`. Read it into a shell variable for the request; never print it.
- Start a request in the background with 420 to 600 seconds, because I need time to press. The first window comes after 45 to 60 seconds, later ones after 10 to 30.

## Not changed

The rules of the step 6 prompt: least memory first, nothing to other people, no private content in the repo or the chat, commit or push only when I ask, ask before a further install, stop for my OK after each step, simple English, short answers, "Your call:" with lettered options.
