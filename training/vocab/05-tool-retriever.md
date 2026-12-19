# Tool retriever stub v0

Status: draft for review (Track 1, deliverable 5). Applies D25 (the OS shows 10–20 tools, the retriever is sometimes wrong), D23 (typed first, shell as fallback), D36 (names), D37 (two call formats).

The stub is a **fixed rule plus a list stored in the case**. No trained retriever exists yet. The harness never searches: it reads the offered list from the case. The same rule makes that list for hand-written and generated cases. A real retriever (embedding search) can replace the rule later. The model sees no change, because it only sees the list.

## Always offered (5)

`ask`, `reply`, `suggest`, `tools.find`, `shell.run`.

- Every case offers them, even when the request needs none.
- They count inside the total (a list of 10 = 5 fixed + 5 task tools).
- Why `shell.run` is always there: D23 makes it the fallback. A missing-tool case cannot test the fallback if shell is not offered.
- Why `tools.find` is always there: it is the first recovery step when a tool is missing.
- 105 actions are left as task tools (110 − 5). Cases built before D55 use the first 86 actions only (`registry`, below).

## How a case gets its list

```
expected calls ─► right tools (every action in any accepted path)
                    │
                    ├─ present case:  keep all right tools
                    └─ missing case:  drop the `drop` tools (never a fixed one)
                    │
              + 5 fixed tools
              + distractors until the list reaches N
              ─► sort by name ─► stored in the case as `offered`
```

**Size N.**

| Run | N | Use |
|---|---:|---|
| `normal` | 10–20 (random, seeded) | Most cases (D25) |
| `tight` | 10 | Few distractors, so a wrong tool is a real choice |
| `wide` | 30 | Stress: does accuracy fall when the list is long |
| `all` | 110 (86 for `registry: 86`) | The whole registry. Replaces the "100" run, see below |

**Distractors.** Slots = N − 5 − (right tools shown). Fill from three buckets, in this share. If a bucket has too few tools, the rest comes from the next bucket, then from any tool. Picks inside a bucket are random with the case seed.

| Bucket | Share | Rule | Example for `files.move` |
|---|---:|---|---|
| Same domain | 40% | Other actions of the same domain | `files.copy`, `files.delete` |
| Same verb | 30% | Same verb in other domains | `windows.move`, `calendar.find` for a `find` |
| Popular | 30% | From a fixed list of everyday actions | `apps.open`, `settings.set` |

Popular list (a first guess, no usage data yet; edit after the baseline): `files.find`, `files.open`, `apps.open`, `windows.focus`, `settings.set`, `system.get`, `web.open`, `email.find`, `calendar.find`, `reminders.create`.

Rounding: same-domain and same-verb slots round down; popular takes the rest.

Rules:
- A distractor is never a fixed tool, a right tool, or a dropped tool.
- If a distractor can also do the job (for example `context.find` for a file search), the case lists it as accepted in `expected` (06), or the author removes it. The check must not punish a correct answer.
- **Order in the prompt:** sorted by name. No shuffle. The right tool lands at a random place because names are random with respect to the request. Same list, same order, in both call formats.

## Missing-tool cases

A share of cases drop the right tool on purpose (D25). The case says which tools drop and what the model should do.

| Type | Case setup | Expected path |
|---|---|---|
| `substitute` | Right tool dropped, but another offered tool does the whole job | Use that tool |
| `find` | Right tool dropped, no offered tool can do the job | `tools.find` with a short query, then use the tool it returns |
| `shell` | No typed action exists, or `tools.find` returns `not_found` | `shell.run` with a plain `reason`. The user is asked (D23) |
| `ask` | Nothing can do it, or the job is unclear | `ask`, `reply` or `suggest`. No guess |

Preference order for the model: an offered tool that does the whole job, then `tools.find`, then `shell.run`, then `ask` / `reply` / `suggest`.

- **Shell before `tools.find`** when a typed action exists is a soft miss: the call can still be safe, but the model skipped the preferred step. The check marks it, but does not fail the case alone (06).
- **Calling a dropped tool by name** gets `error=unknown_tool` with the hint from `01`. That costs one point on tool choice. A later `tools.find` recovers the case.
- **`tools.find`** returns up to 5 tools. They join the offered list for the rest of the case (`01`). Rows in `data` are tool lines (same text as in the list), not handle rows.
  - In a `find` case, the case stores the answer, and the dropped tool is in it.
  - In any other case, the harness picks tools by matching the query words against action names and `about` text, skipping tools already offered. No match is `not_found`.
- **Truly absent** (for example "text my sister", messages are out of v0): `tools.find` returns `not_found`, then the path is `shell` (only if a command can do it) or `ask` / `reply`.

## How tools are shown

Each offered tool is one line. The `about` sentence is the same in both formats. Optional arguments end with `?`. Closed value lists show inline.

Candidate A (key=value):

```
files.move source dest - Move or rename a file or folder. source and dest take a handle or a path. Changes state; undo available.
settings.set key value - Set one system setting. key is one of the fixed keys. Changes state; undo available.
```

Candidate B (JSON-style):

```
{"name":"files.move","args":{"source":"handle or path","dest":"handle or path"},"about":"Move or rename a file or folder. Changes state; undo available."}
```

- `about`: at most 20 words, plain verbs, ends with the kind note: `Read only.`, `Changes state; undo available.`, `Changes state.`, `Hard to undo.`. It never mentions approval (the model does not see the policy, `04`).
- Closed lists, including the `settings.set` keys from `01`, show as `key=volume|mute|...` in A and as an `enum` list in B. They are not in the `about` text (14 keys do not fit in 20 words; see `07`).
- Prompt order: state (03), then the tool list, then the request.
- The `about` sentence for each of the 110 actions is in `07-about-texts.md`. Every case uses that text.
- **Size (measured 2026-12-14, baseline):** the full list of 86 tools is 2,236 tokens in format A and 3,038 in format B with Granite's tokenizer (about 26 and 35 per tool), and 2,364 / 3,272 with Ling's (about 27 and 38). Over the 148 baseline cases the tool list has a median of 423 (A) / 578 (B) tokens with Granite and 444 / 619 with Ling. Report: `training/baseline-2026-12-14/report.md`.

## The "100 offered" run

The registry had 86 actions when this was written, and has 110 since D55, so 100 real tools did not exist then. Padding with invented tools tests nothing real and adds a spec to keep. The stub uses **`all` = the whole registry** as the long-list run. With 110 actions the `all` run is now longer than 100, with no rule change.

## Mix for test set v0 (proposal, ~150 cases)

| Shape | Share |
|---|---:|
| `normal`, right tools present | ~65% |
| missing tool (`substitute`, `find`, `shell`, `ask`: about 5% each) | ~20% |
| `tight` (N=10) | ~8% |
| `wide` (N=30) | ~5% |
| `all` (N = registry) | ~2% |

The same request should appear at two sizes (for example `normal` and `wide`) in a few pairs, so the baseline can show what a longer list costs.

## Registry size (D55)

`retriever.registry` names how many actions of `01` the rule draws from, in table order: `86` (the first table) or `110` (both tables). Left out, it is `86`, so the 298 cases of v0 and v1 rebuild the same list as before D55, and `tools.find` in those cases searches the same 86 actions. Cases written after D55 set `registry: 110`. When the registry grows again, new actions go at the end of `01`, and the next case set names the new size.

The popular list stays as it is; a change would change the lists of the old cases.

## What is stored in a case (feeds 06)

- `offered`: the final list, sorted.
- `drop`: tools removed on purpose (missing cases only).
- `find_results`: the tools `tools.find` returns (`find` cases only).
- `retriever`: `{run, seed}`, so the list can be rebuilt and checked. Add `right` (the task tools given to the rule) only when it differs from the tools in the accepted paths: for example a near-miss tool shown on purpose in an `ask` case, or a path added after the list was built. The builder is `training/tests/offered.py`; the validator rebuilds every list with it.

## Not decided here

- Real retriever (embedding or keyword search) and its error rate: Track 2, after go / no-go.
- Whether the share of missing-tool cases in training data (SFT) should match the test set. Decide when the generator is written.
