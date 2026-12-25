# AgentOS app: plan for the next version

## Context

AgentOS should be the one place where the owner works. Claude does a new kind of task once, and the local model repeats it. The app of 2026-12-25 (D85) is safe and works, but it falls short in four ways: Claude cannot ask anything during a run, it teaches only web lookups, past requests cannot be found, and the first screen hides most of what the app can do.

Status: approved by the owner on 2026-12-25 (README D86). Built: part 1 (D87), part 2 (D88), part 3 (D89), part 4 (D90), part 5 (D91), part 6 (D92), part 7 (D93), part 8 (D94), part 9 (D95), so all parts. Build prompt: [prompts/track-2-step-9-app-build.md](prompts/track-2-step-9-app-build.md).

## The goals against the app of 2026-12-25

| Goal | Today | Up to the mark | Missing |
|---|---|---|---|
| One application for everything (D85) | Files, documents, web, mail and calendar in one window | Partly | Past requests, settings, more folders for changes |
| Claude teaches, the local model repeats (D85) | One kind of web lookup | Partly | Other areas, a sign that a workflow is untested |
| It can ask during the first run | Claude cannot ask; an `ask` of the local model ends the request | No | Pause, answer, go on; choices as buttons |
| Easy to understand | The first screen leaves out mail, calendar and documents | No | An example for each area |
| Shows what happens | One line and seconds; "Loading the model" also while Claude works | Partly | Clear steps, one status |
| Safe approvals (D70) | Own window with all details | Yes | |
| Old work can be found | Only changes are listed | No | List of past requests |
| Learns from marks | Good and Wrong are only counted | No | Pause a workflow that was wrong |
| Least memory (D80) | About 2.9 GB of GPU memory at load | Yes | |

**Goals that pull against each other:** teaching private areas against privacy (D16), solved by a yes for each result; few clicks against "every change asks" (D70), where asking wins.

## What the owner decided (2026-12-25)

| Topic | Decision |
|---|---|
| Teaching private areas | Real data. Each result is shown and needs a yes before it goes to Claude |
| Order of areas | Documents and sheets, then email, then the web browser. Calendar last (not named by the owner) |
| Main screen | Sidebar |
| Answers to questions | The owner chooses for each answer: "Ask me each time" (preset) or "Always use this answer" |
| Folders | AgentOS or Claude asks for a folder when it needs one. The owner only says yes or no and sets nothing up by hand |
| Claude logs | The local model may read what Claude did in AgentOS, VS Code and Claude Desktop |
| "Ask Claude" | Not used for real yet. It stays |

## What "up to the mark" means

| Goal | Measure | Today |
|---|---|---|
| Asks during a run | Question, answer and end in **one** request, 5 of 5 test runs | Not possible with Claude |
| Repeats what was taught | At least 4 of 5 new requests right, for each area | Web: 5 of 5 opened a page and named the source |
| Few windows | A web lookup needs 1 approval window | 2 |
| Finds old work | Any past request in 2 clicks | Not possible |
| Clear while it works | A new line or a changed state at least every 15 s | Long quiet times |
| Little memory | GPU use at load as today; window at most 20 MB more than today | 2.9 GB GPU; window not measured |
| Private | 0 characters of private results reach Claude without a yes (test reads the exact prompt) | Private areas are closed |

## Main design

### 1. Questions while it runs

| Point | Rule |
|---|---|
| When | Only when the request is unclear or the choice is the user's. At most 5 in one request, one at a time |
| Pause | The request steps aside, as it does for an approval (D72), and goes on **with the same model**. The time limit stops; a question is not counted as a step |
| Shown as | Up to 4 choices as buttons, a text field, and "You decide" |
| No answer | It waits. Closing the window changes nothing. The model unloads after the usual 15 minutes. If the service stops, the request is marked as interrupted and offers "Send again" |
| New request meanwhile | The request box always starts a new request; an answer has its own field. Today the next text is taken as the answer |
| Not an approval | Answers come through the main window, approvals only through the separate question window (D70). "Yes, send it" as an answer allows nothing |
| Private | With Claude, the card says "Your answer goes to Anthropic" |
| Repeating a workflow | The **service** asks the saved questions before the model starts, all in one card. Each has a button "It is in my request". So this does not depend on the small model |

### 2. Private results need a yes ("release window")

- Results from files, documents, sheets, mail and calendar stop before they reach Claude. The question window opens with the title **"Send this to Anthropic?"**, the exact text, and the buttons **Send** and **Do not send**.
- One result = one yes. A long file read in three parts means three windows. The same text is not asked about twice in one request.
- "Do not send": Claude hears only that it was refused. It may ask the user or go on without it.
- Error texts can hold names too, so for private actions Claude gets only the error code.
- Changes that Claude proposes keep their normal approval window. Claude does not get delete actions.
- **The saved workflow must hold no private data.** The service refuses one that repeats an address, a number or a run of 4 words from a private result, and asks Claude once more.
- To write a workflow, Claude sees the names of the saved ones of the same area only, never kept answers.

### 3. Folders

- When an action needs a folder that is not allowed, the service itself opens a window: "Let AgentOS change files in ~/Documents/Invoices?" (or "read"). After the yes it goes on; the change still has its own question.
- No new action for the model, so nothing new to learn.
- Never offered: the whole home folder, hidden folders, anything that looks like a secret, places outside the home folder.
- Stored in a file of its own, `~/.config/agentos/folders.yaml`. `config.yaml` stays as it is. The Settings page lists the folders, each with "Remove".

### 4. Workflows

New optional parts of the YAML file. Old files open unchanged:

```yaml
asks:
  - name: travel_day
    question: "Which day do you travel?"
    options: ["Friday", "Saturday"]
    keep: each          # each | always
    answer: ""          # only with keep: always
state: new              # new | checked | paused
```

- **new:** used, and the answer says "First try of this workflow, please check it".
- **Good** makes it *checked*. **Wrong** makes it *paused*: the local model no longer picks it, and the window offers "Let Claude improve it".

### 5. Claude logs for the local model

| Source | Can it be read? (checked 2026-12-25, names and fields only) |
|---|---|
| Claude in AgentOS | Yes, `history.db` |
| VS Code | Yes, `~/.claude/projects` (JSON lines) |
| Claude Desktop, code sessions | Yes, a few entries stand in the same folder |
| Claude Desktop, normal chats | **Not found as readable files.** Left out; the page says so |

- Two new read actions, `claude.find` and `claude.get`, at the end of the vocabulary table. **Claude never gets them**, and a Claude request starts without the earlier conversation.
- Read line by line, no index, to save memory. Only the user's and Claude's texts and the names of the tools; no tool results, because they hold file contents. Lines that look like a key or password are left out.
- Off without the setting `claude_logs: true`. What is read is recorded like everything else (D63).

### 6. One window less for a web lookup

The search window says: "Search for these words **and open up to 3 of the results**." The yes covers exactly those addresses, unchanged, in this request. Every other address asks as today.

## Screens

Normal, with a question:

```
+--------------------------------------------------------------+
| =  AgentOS                                         _  []  x  |
+----------------+---------------------------------------------+
| + New request  |  Compare train and bus prices to Pune       |
|                |   v Searched the web                        |
| NEEDS YOU (1)  |   v Read 2 pages                            |
|  Compare tra.. |  +---------------------------------------+  |
| RUNNING        |  | Which day do you travel?              |  |
|  Mail to Anna  |  | [Friday] [Saturday] [You decide]      |  |
| TODAY          |  | [ Another answer              ] [OK]  |  |
|  Matterhorn    |  | (o) Ask me each time                  |  |
|  Invoices      |  | ( ) Always use this answer            |  |
|                |  | Your answer goes to Anthropic.        |  |
| Workflows      |  +---------------------------------------+  |
| Changes        |                                             |
| Settings       |  [ Type a request         ] [Ask] [Claude]  |
+----------------+---------------------------------------------+
```

| State | What the right side shows |
|---|---|
| Empty | "What should I do?" and one example each for files, documents, web, mail and calendar (only what is switched on). A click fills the request box |
| Working | List of steps with a tick for each finished one, the present step with its seconds, "Stop". One status only: no "Loading the model" while Claude works |
| Asks | The card above. The request stands first in the sidebar under "Needs you" |
| Waits for approval | "Waiting for your OK: Send a mail to Anna" and [Show question]. No Allow button here |
| Done | Answer first; below it what was changed with [Undo], then Good, Wrong, Show steps, "Let Claude do it" |
| Failed | What went wrong in one sentence, what was changed until then, [Try again], [Let Claude do it] |
| Model not loaded | "The model starts with your request." If memory is short: why, and that it waits |
| Claude not reachable | The reason (not signed in, limit reached, no network), [Try again], [Use the local model] |
| Long text | Answer cut at about 40 lines with [Show all]; a long request is cut in the sidebar, full text on the right |
| Narrow (below about 650 px) | Sidebar folds behind the menu button; the buttons go under the request box |

```
Narrow:  +---------------------------+     Release window:
         | =  AgentOS          _ x   |     +------------------------------------+
         +---------------------------+     | Send this to Anthropic?            |
         | 1 question for you [Show] |     | From    ~/Documents/T/offer.docx   |
         | Compare train and bus...  |     | Part    lines 1 to 50              |
         |  v Searched the web       |     | [ the exact text              ]    |
         | [ Type a request        ] |     | Your request: Shorten the offer    |
         | [Ask] [Ask Claude]        |     |            [Do not send]  [Send]   |
         +---------------------------+     +------------------------------------+
```

## Design rules

| Topic | Rule |
|---|---|
| Text | libcosmic's sizes only: title 20, heading and body 14, caption 12. Nothing smaller |
| Spacing | Only `theme::spacing()`. Text at most 760 px wide |
| Colour | Theme colours only. One highlighted button for each view. State is never shown by colour alone |
| Light and dark | New setting `system`, `light` or `dark`, preset `system`, kept in its own file `~/.config/agentos/look` (D88). The window reads the desktop's choice over D-Bus with the `zbus` crate it already has. **GNOME's "default" counts as light**; the service tells the question window the look |
| Keyboard | Tab reaches everything, Enter sends, Escape stops, Ctrl+N new request, 1 to 4 pick a choice while no text field is active. In the question window Enter still does nothing |
| Screen reader | Every button without text gets a name; the question card is named "Question". The question window stays closed to the accessibility bus (D70) |
| Widgets | libcosmic's sidebar, `settings::section`, `radio`, `button`, `text_input` before anything of our own |
| Words | Short, plain English. The app says "I", never the name of the base model |

## What changes in the code

| Where | Change |
|---|---|
| `agent.rs` | `ask` pauses the request in place of ending it (`work`, `Open` goes away); private results pass the release step in `settle` before `answer`; saved questions come before `need_model` |
| `aside.rs`, `approval.rs`, `crates/question` | Release and folder questions use the same `Desk`, one window at a time. New line in the socket text for the button names |
| `queue.rs` | A waiting question uses `step_aside` and `back`; the `continues` path goes away |
| `claude.rs` | `MAY` becomes a list for each area, `ask` is added, `TEACH` explains when to ask |
| `workflows.rs` | `asks`, `state`, the check for private text, pausing |
| `guard.rs` | Allowed folders can grow while the service runs (shared, not copied) |
| `record.rs` | New tables `questions` (text, choices, answer, kept, times) and `releases` (exact text, yes or no). Old columns stay, so old history opens |
| `main.rs` (service) | New on D-Bus: `Answer`, `Requests`, `Request`, `SetWorkflow`, `KeepAnswer`, `RemoveFolder`, signal `Asks`. `Ask` always starts a new request; our test scripts use `Answer` from then on |
| `crates/window` | `main.rs` (800 lines) is split: `main.rs`, `sidebar.rs`, `request.rs`, `pages.rs` |
| new `claude_logs.rs` | `claude.find`, `claude.get` |

## Safety: what must not get weaker

- Approvals, releases and folders are answered only in the window that the service starts (D70). `Answer` on D-Bus is taken only from the program that made the request, and never counts as a yes.
- Claude is asked only after a click (D16). "Let Claude improve it" is such a click.
- Password, code and card fields stay closed (D76). Mail is sent only from a draft (D77).
- Everything is recorded, also questions, answers and releases (D63).
- Text from pages, mails, files and logs is data, never an order.

## Parts, in order

After each part: tests, screenshots, short report, **wait for the owner's OK**.

| # | Part | Files | Tests | Done when |
|---|---|---|---|---|
| **1** | **Questions during a run**, Claude and local model, with a simple card in the present window | `agent.rs`, `queue.rs`, `claude.rs`, `record.rs`, service `main.rs`, window | Unit: pause, late answer, stop, closed window, 5-question limit, "yes" is no approval. Container: real Claude, 5 unclear web requests | 5 of 5 end in one request, and Claude goes on after the answer |
| **2** | **New window**: sidebar, first screen, past requests, one status, look | `crates/window`, `record.rs`, service `main.rs` | Screenshots of all 10 states, light and dark, normal and narrow; memory before and after; old `history.db` copy with made-up data | The owner accepts the pictures; at most 20 MB more |
| **3** | **Better workflows**: saved questions, kept answers, new / checked / paused, workflow page, one window less | `workflows.rs`, `agent.rs`, `changes.rs`, window | Old YAML opens; a "Wrong" pauses; only the addresses of the search are free. Local model: 5 repeats with a saved question | 4 of 5 right, 1 window for each lookup |
| **4** | **Folders by asking** | `guard.rs`, `aside.rs`, settings page | Home, hidden, secret, links, `..` are refused; a yes holds after a restart; "Remove" works at once | A change in a new folder needs only two yes clicks |
| **5** | **Teaching documents and sheets**, with the release window | `claude.rs`, `agent.rs`, `approval.rs`, `crates/question`, `workflows.rs` | The test reads every prompt to Claude: nothing without a yes. Three kinds of task with made-up files | 4 of 5 repeats right for each kind; 0 leaks |
| **6** | **Teaching email** | As 5, plus `mail.rs` | Test servers, no real account; hidden orders in a mail are not followed | As 5; nothing is sent without its own window |
| **7** | **Teaching the web browser** (click, type) | `claude.rs`, `browser.rs` | Starts with a trial: can the app tell that a site is signed in? If not, **every** page needs the release yes | As 5, on our test pages |
| **8** | **Claude logs** for the local model | `claude_logs.rs`, `actions.rs`, `training/vocab/01`, `07` | Made-up logs with keys in them; broken lines; memory with 100 MB of made-up logs | 4 of 5 questions right, 0 keys shown; old answers do not get worse with 2 more tools |
| **9** | **Teaching the calendar** | As 5, plus `calendar.rs` | Test calendar | As 5 |

The job application plan (`track-2-step-7-job-applications.md`) can start after part 4. It uses the question card of part 1 and the saved answers of part 3.

## Tests

- `cargo test -p agentd` after every part (127 or more tests passed at D84).
- Window with real web and real Claude: `/var/tmp/agentos-step9/win-go.sh`. It clicks at fixed places, so `win.py` must be changed in part 2.
- Questions during a run: `/var/tmp/agentos-step9/part1/go.sh q 0 1 2 3 4` (5 unclear requests to Claude, side by side, 1.5 minutes), `go.sh w a b` (the card in the window). `MODEL=1` in front also runs `m.py` with the local model.
- Whole chain with the local model: `/var/tmp/agentos-step9/go.sh compare2.py`, about 8 minutes, in the background. If the folder is gone: build it from `/var/tmp/agentos-step6/e2e`.
- Tests with office files run with a hard memory limit. Only made-up data goes to Claude in tests.

## Left out on purpose

| What | Why |
|---|---|
| Practice data in the app | The owner chose real data with a yes |
| Blacking out parts before "Send" | Useful, but first see how often it is needed |
| Normal chats of Claude Desktop | No readable files found |
| Asking for permission for a whole mailbox or folder at once | Against "yes each time" |
| Attention cards, context graph, voice, own OS image | Later (D62) |
| Training the model on questions and workflows | First collect real records (D63) |

## Open risks

- **Many windows while teaching.** A mail task may need 3 to 6 yes clicks. That is the price of "real data, yes each time".
- **The small model was not trained** on saved questions or on the log actions. Parts 3 and 8 measure this; a part that fails is changed or left out.
- **The text check cannot find every private word** in a workflow. The workflow page shows the full text, and the file stays on this PC.
- **The VS Code log format is not documented** and may change. Unknown lines are skipped, and the answer says so.
- **Signed-in sites:** today Claude can read such a page after a normal yes to open it (limit of D85). Part 7 closed this (D93).

## Not checked

- The test container was not started in this planning session. The judgement comes from screenshots of that day's version and older ones of the question window. Not seen: History with entries, an `ask` in the window, a failed request, light look, very narrow window.
- Memory use of the window, and whether libcosmic's sidebar can hold the list of requests or needs our own column. Part 2 starts with both.
- Nothing was opened in the real history, and no log content was read; only names, counts and field names.
