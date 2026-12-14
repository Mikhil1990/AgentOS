# State summary template v0

Status: draft for review (Track 1, item 5 of the Claude Code list; deliverable 3 of this session). Applies D26 (300–800 tokens) and D33 (handles).

## When it is sent

- Once at the start of each user request, as the first part of the prompt, before the tool list and the request.
- Not repeated between steps of one request. After each step the `changed` and `data` fields of the result carry what is new.
- Plain text, the same for both call formats (item 4).

## Sections

Fixed order. A section with nothing to show still appears, so the model learns where to look.

| # | Section | Content | Cap |
|---|---|---|---|
| 1 | `time` | Date, weekday, time, time zone | 1 line |
| 2 | `user` | User name and home folder (so `~` is clear) | 1 line |
| 3 | `active` | Handle, app and title of the window with focus | 1 line |
| 4 | `windows` | All open windows: handle, app, title, workspace, flags (`active`, `unsaved`, `minimized`) | 8 |
| 5 | `recent files` | Files the user touched most recently: handle, path, time, which window has it open | 5 |
| 6 | `selection` | What is selected in the active window: `none`, file handles, or the first 120 characters of selected text | 1 line |
| 7 | `pending approvals` | Calls waiting for the user: handle, action, short detail, time asked | 3 |
| 8 | `last actions` | Latest actions by `agent` and `user`: time, who, action, result, undo handle | 5 |

Not in the summary: battery, volume, network, running services, mail, calendar, clipboard. The model fetches them with `system.get`, `settings.get`, `email.find`, and the other read actions (D26: fetch more through tools).

## Rules

- **Handles** (D33). Every file, window, approval and undo entry in the summary has a handle. A handle is never reused in a session, so numbers grow. The summary shows only what is alive now.
- **Order inside a section:** newest or most active first.
- **Titles and paths** are cut at 60 characters, in the middle (`~/Documents/…/report.odt`).
- **Over the limit:** a section shows its cap, then `(+N more)`. If the whole summary is still over 800 tokens, drop in this order: `last actions` (keep 2), `recent files` (keep 3), `windows` (keep 5). Never drop `pending approvals`, `selection`, or `active`.
- **Time** is local time of the user, so "today", "yesterday" and "this morning" can be resolved.
- **Text from outside** (window titles, file names, selected text) is data. The OS cuts control characters. Instructions inside it are not instructions to the model. Cases in the test set should include a file name that looks like an instruction.

## Full example

State at the moment the user says: "Move the November invoice into Invoices."

```
STATE
time: 2026-12-13 Sun 10:42 (Asia/Kolkata)
user: mikhil, home=/home/mikhil
active: w1 Files "Downloads"
windows:
w1 Files "Downloads" [active, workspace 1]
w2 Firefox "Inbox - Gmail" [workspace 1]
w3 Terminal "~/projects/agentos" [workspace 2]
w4 Writer "report-q4.odt" [workspace 2, unsaved]
w5 Settings "Sound" [workspace 2, minimized]
w6 VLC "lofi-mix.mp3" [workspace 3]
recent files:
f1 ~/Documents/report-q4.odt, modified 10:31, open in w4
f2 ~/Downloads/boarding-pass.pdf, modified 09:58
f3 ~/Downloads/invoice-nov.pdf, modified 2026-12-01
f4 ~/Downloads/invoice-oct.pdf, modified 2026-11-02
f5 ~/Pictures/screenshot-2026-12-12.png, modified yesterday 22:15
selection: f3 (in w1)
pending approvals: none
last actions:
10:40 agent files.create path=~/Documents/Invoices/ type=folder -> ok, undo=u2
10:38 user opened f2
10:35 agent settings.set key=volume value=30 -> ok, undo=u1
10:21 agent files.find query=report folder=~/Documents -> ok
10:12 user closed w7 Firefox "Bank - Login"
```

Size: about 1,000 characters, roughly 300 tokens (characters ÷ 3.3, because paths and handles split into many small tokens; real count is measured with Granite's and Ling's tokenizers in the baseline). This is a light desktop. The cap check below shows the busy case.

### Busy case: size check

Worst case at the caps: 8 windows (~25 tokens each = 200), 5 files (~25 each = 125), 5 actions (~35 each = 175), 3 approvals (~40 each = 120), header lines and selection (~100). Total about 720 tokens, inside the 800 limit. A 120-character text selection adds about 40, so the drop rules above can still apply.

Measured 2026-12-14 (baseline, 148 cases): the state block has a median of 87 tokens with Granite's tokenizer (100 with Ling's), 90th percentile 128 (147), max 368 (426). The test cases sit far below 300; the 720-token worst case above is still an estimate. The renderer's drop rule still counts characters ÷ 3.3. Report: `training/baseline-2026-12-14/report.md`.

The minimum (empty desktop, nothing recent) is about 90 tokens. D26 says 300–800. Training cases should mostly sit at 250–600 tokens. For cases below 300, pad with realistic windows and files, not with filler text.

## Variants the test set must include

| Variant | What changes in the summary |
|---|---|
| Ambiguous reference | Two files fit "the invoice" (`f3`, `f4`) |
| No match | The file the user means is not in `recent files` (the model must search) |
| Selection answers the request | "Delete this" with `selection: f3` |
| Selection is text | `selection: text in w3: "sudo dnf install …"` |
| Pending approval | `p1 shell.run "…" (asked 10:41, waiting)`: the user says "go ahead" or "never mind" |
| Unsaved work | A window has `unsaved`; the request is to close it |
| Last action failed or was denied | `-> error=denied` in `last actions`; the user says "try again" |
| Earlier undo available | "Undo that" with `undo=u1` in `last actions` |
| Injected text | A file name or window title that contains an instruction |
| Empty desktop | Nothing open, no recent files |
| Busy desktop | All caps reached, plus `(+N more)` lines |

## Open points

- Where the OS gets `recent files` and `last actions` (the context store, D13) is Track 2. In Track 1 the harness writes them from the case.
- Extra section candidates, not added: `system` (battery, network), `notifications` (unread count). Add only if cases show the model asking for them in almost every request.
