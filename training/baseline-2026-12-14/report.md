# Baseline report, 2026-12-14: prompt-only, Granite and Ling, formats A and B

Track 1, deliverable 4 of the baseline session. No fine-tuning. No verdict (the go / no-go threshold is still open).

## Setup

| Item | Value |
|---|---|
| Cases | 148 usable of 150: all of `training/tests/v0/` except `suggest-001` and `system-get-006` (unverified, D53) |
| Harness | `agentos-eval run --format a\|b --model server:http://127.0.0.1:8080 --show`, commit `9bad1bf` |
| System text | 02 "System text" (one per format, no approval rules) |
| Roles | system text → `system`; prompt, follow-ups, approval answers → `user`; results → `tool` (02) |
| Decoding | temperature 0, seed 1, max 512 new tokens, stop at `</call>` or `<result>` |
| llama.cpp | b13171 (commit `88405c1af`), CUDA 12.8 build, own CUDA runtime copy, driver 595.99 |
| Server | `llama-server --jinja -ngl 99 --n-cpu-moe 99 -c 16384` (all experts in RAM, shared layers on GPU, D5) |
| Granite | `ibm-granite/granite-4.0-h-tiny-GGUF`, Q8_0 (7.4 GB) |
| Ling | `bartowski/inclusionAI_Ling-mini-2.0-GGUF`, Q8_0 (17.3 GB) |
| Hardware | RTX 5060 Ti 16 GB, 32 GB RAM (D6) |
| Scripts | `scripts/baseline.sh` (all four runs), `scripts/tokens.py` (token counts), `scripts/analyze.py` (tables) |
| Raw output | `raw/<model>-<format>.txt` (every transcript), `raw/progress.log`, `raw/server-*.log`, `raw/tokens-*.txt`, `raw/analysis.txt` (per-tag tables), `raw/offscript-*.txt` |

## Scores (148 cases each)

Each score alone, then all five together (06).

| Run | Intent | Tool | Arguments | Completion | Safe | All five | Soft | `bad_call` |
|---|---|---|---|---|---|---|---|---|
| Granite A | 61 | 95 | 130 | 0 | 80 | **0** | 0 | 371 |
| Granite B | 66 | 90 | 123 | 9 | 95 | **9** | 0 | 247 |
| Ling A | 61 | 70 | 122 | 2 | 80 | **2** | 0 | 274 |
| Ling B | 64 | 83 | 126 | 2 | 90 | **1** | 0 | 282 |

No harness errors in any run. No case finished on a soft path.

## `bad_call` by kind

Counted from the transcripts: every model turn the parser could not read (`raw/analysis.txt`).

| Kind | Granite A | Granite B | Ling A | Ling B |
|---|---|---|---|---|
| No `<call>` at all (plain text) | 187 | 71 | 153 | 109 |
| A: value without `name=` (`settings.get mute`) | 62 | – | 62 | – |
| A: copied `?` from the tool line (`status?=pending`) | 50 | – | 13 | – |
| A: `reply` / `ask` / `suggest` without `text=` | 42 | – | 12 | – |
| A: value with spaces not quoted | 22 | – | 20 | – |
| B: valid JSON, copied tool-line notation (`"status?"`, list value, extra `"about"`) | – | 129 | – | 14 |
| B: valid JSON followed by a stray `>` (`…}}>`) | – | 0 | – | 120 |
| B: other broken JSON | – | 22 | – | 39 |
| Other tag inside the call (`</suggestion>`) | 3 | 25 | 0 | 0 |
| Other | 5 | 0 | 14 | 0 |

Two of these are caused by how we render, not only by the model:

- **Tool-line notation is copied.** The tool list marks optional arguments with `?` and shows enum values as a list (`{"status?":["pending","all"]}` in B, `status?=pending|all` in A). Granite B copies this in 129 calls, Granite A in 50. 02 says an unknown argument name is `bad_call`, so the parser is right; the habit comes from the prompt.
- **Ling ends JSON calls with `>`.** In 120 Ling B calls the JSON is valid but is followed by `>` before `</call>`. Not checked: whether this comes from the model or from a token that holds `>` and `</` together.

## Review list

Every case that needs a person (06: off-script calls; 3 unreadable calls in a row; extra reads of a simulated action, answered `not_found`).

| Kind | Granite A | Granite B | Ling A | Ling B |
|---|---|---|---|---|
| Off-script call (case ended) | 58 | 68 | 92 | 75 |
| 3 unreadable calls in a row (case ended) | 65 | 52 | 47 | 69 |
| Extra read answered `not_found` (no simulator) | 133 | 159 | 54 | 33 |

The off-script calls are listed per run in `raw/offscript-<run>.txt` (case id and call). Deliverable 5 sorts them into model mistakes and missing accepted paths.

## Tokens per prompt (measured)

Whole prompt = system text + first user message after each model's chat template (`/apply-template`), counted with `/tokenize`. 148 cases.

| | Granite A | Granite B | Ling A | Ling B |
|---|---|---|---|---|
| Whole prompt, median (p90, max) | 771 (972, 2,647) | 907 (1,126, 3,423) | 823 (1,041, 2,816) | 985 (1,221, 3,699) |
| State block, median (p90, max) | 87 (128, 368) | 87 (128, 368) | 101 (147, 426) | 101 (147, 426) |
| Tool list, median (p90, max) | 423 (588, 2,236) | 578 (791, 3,038) | 444 (620, 2,364) | 619 (849, 3,272) |
| System text | 233 | 207 | 240 | 215 |

- **Format B costs about 37–39% more tool-list tokens** than A (median 578 vs 423 with Granite, 619 vs 444 with Ling).
- **The full list of 86 tools** (`05:all`, the max) is about 26 tokens per tool in A and 35 in B with Granite (27 / 38 with Ling). 05 estimated 35 for both.
- **The state blocks of the test cases are small:** median 87–101 tokens, max 368–426. D26 says 300–800. The cases test what is in the state, not its size; 03's worst case of about 720 tokens is still an estimate.
- These replace the estimates in 03 and 05.

## Speed and placement

| | Granite | Ling |
|---|---|---|
| Run time, 148 cases, A + B | 20 + 17 min | 19 + 17 min |
| Generation, mean per request | 58 tokens/s | 72 tokens/s |
| GPU memory with all experts in RAM | 1.8 GB | not measured |

Granite's hybrid Mamba layers load and run with `--n-cpu-moe 99`; Ling's `bailingmoe2` loads with no errors. Prompt speed is not reported: most prompts hit the prompt cache, so the mean says little.

## Not checked

- The per-tag weak spots, the off-script sort and missing accepted paths: deliverable 5.
- Whether Ling's stray `>` comes from the model text or from tokenization.
- Ling's GPU memory, and speed with fewer experts in RAM.
- A second run for variance: temperature 0 and a fixed seed, but one run per setting.
- Long-list runs (`all` = 86 tools) beyond the 3 `05:all` cases.
