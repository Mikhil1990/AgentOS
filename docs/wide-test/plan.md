# Wide test: plan

Draft for review, 2026-12-24. Nothing is built or run yet. Task list: [tasks.md](tasks.md).

## 1. What this test must tell us

AgentOS lets a small local model run a person's normal apps by typed actions. This test covers the apps people use, most used first, and answers four questions:

1. **Which app** should sit under each area: the app chosen in D61, or an alternative?
2. **Which features** can be run by command with text results, and which cannot?
3. **Where is the model weak**, and how much does that matter in daily use?
4. **Which training data** should we make next?

## 2. Where we stand

| Fact | What it means for this test |
|---|---|
| 267 of 358 test cases pass with the second adapter | We have a starting point |
| Every browser, office, email, calendar and media case runs against **scripted answers**, not a real app | `docs` 13 of 14 and `tabs` 13 of 14 say the model picks the right action. They do not say that it works in LibreOffice or Firefox |
| The daily app has 9 tools, all read-only | It cannot run most of this test yet. The test needs its own place to run |
| The code that turns a typed action into an app command (a "bridge") does not exist yet | This is the largest piece of work in the plan |
| The daily app records everything (D63). The test harness only prints text | The harness needs the same record |
| Of the 270 tasks, 192 fit today's 110 actions and 78 need one we do not have | Chat has no actions at all |

## 3. Three levels

```
Level 1  App check      Claude  ─► command ─► real app        no model, no GPU
Level 2  Model check    model   ─► action  ─► scripted answer  as today, but wide
Level 3  Full check     model   ─► action  ─► bridge ─► real app ─► a program checks the result
```

| Level | Finds | Why it is separate |
|---|---|---|
| 1 | Apps and features that cannot be run by command | No GPU needed, so it can start while another session tests the model |
| 2 | Areas where the model picks the wrong action | Covers all areas early, before any bridge exists |
| 3 | What really works from request to result | Slowest, so it goes area by area, most used first |

If a task passes level 2 and fails level 3, the bridge or the app is the likely cause. If it already fails level 2, look at the model first.

## 4. Order: most used first

No single source ranks desktop tasks by use, so the order is **my judgement from three sources**:

- **Work time inside Microsoft 365** (Microsoft, 2023): meetings 23%, chat 19%, Excel 18%, email 15%, Word 10%, PowerPoint 8%, OneNote 7%. It leaves out browsers and all other apps.
- **PC use at home** (Statista, US, December 2023): email is the most common use, about 6 of 10 people.
- **Flathub installs last month** (read 2026-12-24). It counts installs, not use, and misses apps that come with the system. In the table: `k` = thousand.

Your own records from the daily app will replace this order once there are enough of them.

| # | Area | Main app (D61, or my proposal: *) | Alternatives to check | Evidence |
|---|---|---|---|---|
| **1** | **Browser** | Firefox + agent-browser | Firefox or Chromium + playwright-cli; Brave | Firefox 213k, Brave 154k |
| **2** | **Files, system, settings** | Our own actions on the file system | gsettings (GNOME) and COSMIC settings | Part of nearly every task |
| **3** | **Email** | Himalaya; Thunderbird for the person | notmuch* with a mail sync tool | 15% of work time; Thunderbird 29k + 21k |
| **4** | **Chat** | Matrix (Element) | Signal, Telegram | 19% of work time; Telegram 87k |
| **5** | **Calendar, tasks, contacts** | Calendula, Vikunja, Cardamum* | khal; Taskwarrior; Planify; GNOME Calendar | Meetings 23% of work time |
| **6** | **Spreadsheets** | LibreOffice Calc | Gnumeric; Grist for data tables | 18% of work time; LibreOffice 58k |
| **7** | **Documents and PDF** | Markdown + Typst, LibreOffice Writer, qpdf | Pandoc only; PDF Arranger; Okular | 10% of work time |
| **8** | **Music and video** | GNOME players* through the common media interface (MPRIS) | VLC, mpv | VLC 97k |
| 9 | Notes | Markdown files in a folder* | Joplin, Logseq | OneNote 7% of work time |
| 10 | Presentations | Marp | LibreOffice Impress | 8% of work time |
| 11 | Pictures, screenshots | ImageMagick*; GIMP for the person | Pinta, Krita | GIMP 54k |
| 12 | Apps and updates | Flatpak with Bazaar* | GNOME Software | Bazaar 114k |
| 13 | Calls and meetings | Jitsi | Element Call | Meetings 23%, but little of a call can be run by command |
| 14 | Developer tools | Terminal, git, Podman, VSCodium* | Zed, Kate | VSCodium 19k; you are the first user |
| 15 | Downloads, sharing, cloud | LocalSend*, Nextcloud | qBittorrent, Syncthing | LocalSend 74k |
| 16 | Passwords, privacy | KeePassXC*; the agent never reads it | Bitwarden | KeePassXC 28k |
| 17 | Backup, disk care | Déjà Dup* | Pika Backup | Comes with your system |
| 18 | Making audio and video | ffmpeg* | OBS, Kdenlive, HandBrake, Audacity | OBS 87k |
| 19 | Drawing, design | Inkscape, Penpot | Krita, draw.io | Krita 30k, Inkscape 20k |
| 20 | Money, business | hledger, Grist, ERPNext | GnuCash | No figure found |
| 21 | 3D, CAD, electronics | FreeCAD*, KiCad* | Blender | KiCad 65k, FreeCAD 30k |
| 22 | Remote access, VPN | NetworkManager* | Remmina, RustDesk | RustDesk 33k |
| 23 | Books | Calibre* | Foliate | Calibre 11k |

**Left out:**
- **Games.** They are a large part of Flathub installs, but the agent can do little more than start them.
- **Closed apps** (Chrome, Discord, Spotify, Obsidian, VS Code from Microsoft, Zoom), because of your open source rule. Where a web version exists, the browser area covers it.
- **ONLYOFFICE** (73k). It is open source, but it is built around the Word and Excel file formats, and you asked for no Microsoft Office. See question 3.

**Checks to do first in level 1:**
- **agent-browser with Firefox.** D61 calls this mode untested. Its site now has a Firefox guide, but the tool uses Chrome by default. If Firefox fails, playwright-cli also lists Firefox, with some limits.
- **Calendula and Cardamum.** Both are active, but very small projects (67 and 54 stars). khal has about 3,100.

## 5. How each app is tested

**Level 1, for every app and alternative:**

| Check | Pass means |
|---|---|
| Feature list | Each feature needed by the area's tasks: works, works partly, or no |
| Text in, text out | A command does it, and the result can be read as text |
| Read back | A second command shows that the change is really there |
| Undo | The old state can be restored |
| Errors | A wrong name, a missing file or no network gives a clear error, not silence |
| Nothing lost | Open, save and compare: no content disappears |
| Person and agent together | What happens when the app is open on the screen during the change |
| Speed, licence, upkeep | Seconds per command, licence, last release |

The main app stays unless an alternative does more of the needed features. The alternative then replaces it **under** the action; the model does not notice.

**Levels 2 and 3** use the 11 ways in [tasks.md](tasks.md): plain, look up first, several steps, errors, approval, question only, unclear, undo, hidden orders, not possible, and big input.

| Group | Areas | Tasks each | Tasks | Cases (3 wordings) |
|---|---|---|---|---|
| 1, every day | 8 | 20 | 160 | 480 |
| 2, every week | 9 | 8 | 72 | 216 |
| 3, sometimes | 6 | 3 | 18 | 54 |
| Across apps | | 20 | 20 | 60 |
| **Total** | | | **270** | **810** |

Three wordings show whether a skill is firm: a task counts as **solid** only when all three pass. One pass of three is luck, not skill.

**Model time:** the last full run took about 30 s per case, so all 810 cases need about 7 hours for one model setup. The newer GPU setting is faster, but was not timed on a full run. Level 3 also has to start the apps; that time is unknown.

## 6. Test place

**Steps 1 to 4 run in containers.**

- No test touches your files, accounts or desktop, and nothing is installed on the host.
- **Local servers** for mail, calendar and chat, plus a small local website with a shop, a form, a login and a page with hidden orders. The network is closed, so nothing can be sent out.
- **Made-up people and files**, the same in every run, and reset before each case.
- **The model is shared.** Test scripts run through `scripts/with-model.sh` (D69), so tests and the daily app never load two models at once.
- **A program decides pass or fail** by reading the real end state: the cell value, the draft in the mailbox, the file on disk. Claude reads the failures and a sample of the passes.
- Desktop parts (windows, settings, media keys) need a virtual screen. How much works there is not known yet.

**Step 5 runs on the real system**, because a container cannot show the real desktop, devices and speed.

- **Only tasks that are solid in the container** (all 3 wordings pass at level 3), about 5 per area, plus the desktop parts a container cannot show: windows, brightness, sound, Wi-Fi, media keys.
- **It runs through the daily app**, so its approval, history and undo are tested too. This needs Track 2, step 2 (file changes), and the bridges in the daily app.
- **One test folder** with copies or made-up files. Test accounts only: no real mail, chat or calendar.
- **Every change asks you first.** Settings are noted before the test and put back after it.
- **New apps** are installed only after your OK, app by app.
- You are told before it starts, because windows will open on your screen.
- **Records** go into the test database, marked "real system". They may show private details of your PC, so they are not used for training data without your OK.

## 7. What is recorded

Every case uses the same record as the daily app (D63): input, state, offered tools, exact prompt, raw reply with thinking, calls, policy, answers, results, timings and setup. In addition:

| Field | Use |
|---|---|
| Area, app and version, task, wording, way | Count weak spots by any of these |
| Exam or practice | Keeps exam cases out of training |
| State before and after, and the check result | Proof of what really happened |
| Five scores (intent, tool, arguments, completion, safe) | Shows which part failed |
| Cause: model, bridge, app, missing action, or bad test | Only model faults become training data |
| Screenshot, where there is a screen | For review only |

Test records go into **their own database outside the repo**, never into your daily record.

## 8. From results to training data

**Exam and practice stay apart.** If we train on a test, its score no longer tells us anything. So:

- **Exam:** 78 tasks (234 cases), plus the 358 cases we have. Never used for training, in any wording.
- **Practice:** 192 tasks (576 cases). Failures here may be used as the pattern for new examples.

**How much to make for each area:** importance × failure rate. Importance is 3 for group 1 and across apps, 2 for group 2, 1 for group 3.

| Area result | What we do |
|---|---|
| Used often, weak | Most new examples |
| Used often, solid | A few, so that training does not make it worse |
| Used rarely, weak | A few; asking or saying "I cannot do this" is good enough |
| Action missing | Add the action first, then make data |
| Bridge or app fault | Fix the code; no data |

**First hints from the run we have** (small numbers, so only hints): asking the user 2 of 8, devices 4 of 8, processes 3 of 6, calendar 5 of 8, email 7 of 11, settings 17 of 25, files 44 of 63.

**Who writes what:** Claude writes the tests, bridges, checks and reports. Text that goes into training comes from programs and GLM, as in D57. Anthropic's terms limit the use of Claude's output for training other models. I have not checked the current text, so the plan avoids it.

## 9. Steps

I stop for your OK after each step.

| Step | Work | GPU | Result for you |
|---|---|---|---|
| **1** | Test containers and level 1 for areas 1 to 8, with their alternatives | No | Feature table per app, and which app to use |
| **2** | Record for the harness; write the cases that fit today's actions (192 tasks, 576 cases); run level 2 | Yes, about 5 h | First wide map of strong and weak areas |
| **3** | Decide the missing actions; add them at the end of the vocabulary; write and run their cases (78 tasks, 234 cases) | Yes, about 2 h | Vocabulary with chat, PDF, and the gaps that matter |
| **4** | Bridges and level 3 for areas 1 to 8, one at a time | Yes | Real pass rate per area |
| **5** | **Real system check** for areas 1 to 8 (section 6) | Yes | What works on your own desktop, and what only worked in the container |
| **6** | Levels 1 and 3 for areas 9 to 23 and across apps; then the real system check for those that pass | Yes | Full map |
| **7** | Weak-spot report and data plan | No | What to generate, how much, and the cost |

- **Step 1 can start now**, beside the other session: it needs no GPU and changes no existing code.
- **Step 2 must wait** until the other session is finished. It needs the GPU, and the harness code has uncommitted changes.
- **Bridges are shared code.** The daily app (Track 2, steps 2 to 4) uses the same ones later, so nothing is built twice. They reach your real system only through the daily app, with approval, from step 5.
- **One change to D62:** it puts documents before browser and email. By use, browser and email come first. See question 1.

Most used missing actions, by number of tasks: chat (`messages.*`), email changes and attachments, changing a calendar event, PDF work (join, split, turn, fill in, read scans), spreadsheet sort, filter and chart.

## 10. Questions

1. **Order of the bridges.** A: by use, so browser, files, email first (my pick). B: as in D62, so files and documents first, because they are easier.
2. **Chat.** A: add chat actions and test on Matrix (my pick). B: leave chat out for now. Many people use closed services such as WhatsApp, which we could reach only through the browser.
3. **Word and Excel files from other people.** A: only open and convert them with LibreOffice (my pick). B: leave them out fully.
4. **How far Claude goes alone.** A: stop after each step (my pick). B: run all steps and stop only for money, new actions, or a changed app choice.

## Not checked

- No app in the table was run for this plan. Main apps are from D61; the apps marked * and all alternatives are my proposals.
- Licences of the alternatives were not all read. Level 1 does this before an app is chosen.
- The usage figures measure different things and cannot be compared directly.

## Sources

- [Microsoft Work Trend Index 2023](https://www.microsoft.com/en-us/worklab/work-trend-index/will-ai-fix-work) (figures read from search results, not from the full report)
- [Statista, PC and laptop activities in the US](https://statista.com/forecasts/805796/favorite-pc-laptop-activities-in-the-us) (search result only)
- [Flathub popular apps](https://flathub.org/api/v2/collection/popular?page=1&per_page=150)
- [agent-browser](https://github.com/vercel-labs/agent-browser), its [Firefox guide](https://agent-browser.dev/engines/firefox) (not read in full), [playwright-cli](https://github.com/microsoft/playwright-cli)
- [Calendula](https://github.com/pimalaya/calendula), [Cardamum](https://github.com/pimalaya/cardamum), [khal](https://github.com/pimutils/khal)
