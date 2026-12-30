# AgentOS app: runs and workflows

Status: parts and order approved by the owner on 2026-12-26. All four parts are built: 1 (D107), 2 (D108), 3 (D109) and 4 (D112).

## Goal

The owner can see what each run did, change a workflow that is new or old, start it from the window, and fix a run that is stuck. Functionality comes first. The window must also look good enough to show in screenshots.

## Order

| Part | What | Why at this place |
|---|---|---|
| 1 | Run data | Everything else reads it |
| 2 | Process tab and run history | The owner sees what is wrong before changing it |
| 3 | Manage, edit and run workflows | Edits are tied to versions, so their effect can be seen |
| 4 | Fix a stuck run | Needs 1 to 3 |

## What is there today (read in the code, 2026-12-26)

| Area | Today | Missing |
|---|---|---|
| Record (`history.db`) | requests, turns, calls, questions, steps, changes, releases, events | Which version of a workflow a run used; which page or workflow step a call belongs to; where and why a run stuck |
| Workflow files | A save over an existing name moves the old file to `old/`. A change in place (state, kept answer) keeps nothing | A numbered list of versions, who made each, and a way back |
| Window | Steps as text lines, mostly behind "Show steps". Workflows can be paused or removed | Process view, run history, editor, "Run" |
| Choice of a workflow | The local model picks one; a site workflow only when the request names the site | The owner picks |
| A stuck run | Stop, Continue, Start over | Pause, tell it what to do, keep the fix |

## Part 1: Run data

| Point | Rule |
|---|---|
| A run | One request and all requests that went on from it (`goes_on`) are one run |
| Per run | Workflow name and **version**, who did it (local or Claude), start, end, seconds, steps, questions, approvals, end kind, rating |
| Per step | Time, page (its mark and heading), workflow step, action, arguments, result, error, who decided (model, app, owner) |
| Stuck | The last step that failed or did not finish, with one reason from a fixed list: error on the page, not found, refused, question open, out of steps, out of time, stopped, service ended |
| Corrections | Answers, refused approvals, "tell it what to do", and fields the owner changed where the app can see that |
| Versions | New table: name, version, full text, time, made by `claude`, `app` or `owner`, one line of what changed. The app writes a form workflow after each page, so it gets **one** version for each run, not one for each write |
| Secrets | As today: keys (`vault:<key>`), never values |

Add columns and tables only; an older `history.db` must open. Prefer a query over a copy of data that is already there. First step of the build: a short list of what is really missing, checked against a made-up run.

**Done when:** for one run by each model, one query gives every row above.

## Part 2: Process tab and run history

A request gets two tabs, **Answer** and **Process**.

```
 Run 3 of "Apply on example.com"   version 4   on this computer   2 min 10 s
 [ 3 pages done ] [ 1 question ] [ 2 approvals ] [ stuck: no ]

 (v)  Open the page                                              4 s
  |
 (v)  Personal data      9 fields filled                        38 s   v
  |     read page . fill 9 fields . press "Next"
  |
 (>)  Experience         filling                                12 s
  |
 ( )  Documents          known from last time
  |
 ( )  Send               asks you
```

- A card for each page or step. State by icon **and** word, never by colour alone: done, running, waits for you, failed, not yet.
- A card opens to each call: what was done, values (secrets hidden), result, time, the model's thinking, the error.
- Live while it runs, and the same for past runs.
- Pages that are only known from the workflow are drawn faded.

Workflow page, **Runs**:

- One line for each run: date, version, who, result, time, questions. A click opens its Process tab.
- On top: runs, share that finished, usual time, and "usually stops at: <page>".
- A small bar chart of the last runs (time, finished or not).
- The same numbers for each version, so an edit can be judged.

**Done when:** the owner can say from the window where a failed run stopped and why, without the log.

## Part 3: Manage, edit and run

**List:** all workflows as cards with state (new, not finished, checked, paused), site or area, last run, share that finished. Filter by state.

**Editor:**

| Workflow | What can be changed |
|---|---|
| All | Title, when to use it, examples, questions, choices, saved answers, **own instructions** (at most 5, 400 characters each) |
| Web form | Also an instruction for each page. The loop of read, fill, press stays |
| Others | Also steps: add, remove, move, change action, arguments and note |

- A save goes through `Workflow::check`; an error names the line. Every save is a new version.
- **Versions:** list, difference to the one before, "Go back" (which makes a new version).
- A page instruction reaches the model only when that page is open, as site notes do (D102). This keeps the local model's context small.
- Instructions are the owner's own words. The window says that with Claude they go to Anthropic. A saved secret value in them is replaced by its key.
- **No instruction changes the guards:** approvals, declarations, the send button, and visa, pay and health stay in the code.
- Only the window may save (checked as for `Answer`). The YAML file can still be edited by hand.

**Run:** the button opens a form with the inputs and questions, filled from saved answers and My data; a secret shows only its key. The owner picks "On this computer" or "With Claude". The service uses exactly this workflow and does not ask the model which one fits.

**Done when:** a new and an older workflow are edited, saved, run from the button, and the run shows the new version; "Go back" restores the old text.

## Part 4: Fix a stuck run

| Where | Buttons |
|---|---|
| While running | **Pause** (after the present step) and Stop |
| Paused, or a step failed | **Tell it what to do** · **Let Claude do this part** · **I did it myself, go on** |
| After it goes on well | "Remember this for next time?" shows the text, which can be changed, and saves it as a page or workflow instruction in a new version |

- A paused run steps aside as for a question (D72) and keeps its page open.
- "Let Claude do this part" is a click that allows it to go to Anthropic (D16). The window says so.
- After "I did it myself", the model reads the page again before it does anything.
- If the service ended, the browser is gone: "Continue" as today (D103), now with a text field. A run without web pages has "Send again".
- Nothing that may have sent something is pressed again without a question (D103).

**Done when:** on our test form with a made fault, each of the three buttons leads to the end, and the remembered instruction avoids the fault in the next run.

## Look

The window must look finished enough for screenshots in the README.

- One visual language: cards, one spacing scale, clear titles, state badges with icon and word, a timeline with a connecting line, number tiles and a small chart for runs.
- Empty pages say what to do, with an icon.
- Light and dark, normal and narrow.
- The limits of D88 stay (theme colours, keyboard, screen reader). Window memory: at most 20 MB more. Movement only where it says something.
- Before part 2 is built in full, the owner sees one real screenshot of the Process tab and says yes or no to the style.

## Screenshots

- `scripts/screenshots.sh` starts the window with **made-up demo data** (own history, keyring and browser profile) and writes the pictures to `docs/screenshots/`.
- Pictures: Process tab, run history, workflow list, editor, fixing a stuck run, "Run" form; light and dark.
- The README gets a "Screenshots" section with them.
- The repo is public: no real name, address, company, site or history in any picture.

## Not in this plan

Notifications, settings page, health panel, search, attach files, run for a list, schedules, training data page. The owner left them for later.

## Risks

- The local model may not follow free instructions well. Part 3 measures this on the test form.
- libcosmic may not have a ready timeline or chart. Build them from rows and containers first.
- Pause at any step touches the queue and the loop. It is the riskiest change, so it comes last.
