"""Finalize a generated run (D57): export kept cases to native training lines and count them.

Usage (from the repo root): python3 training/data-gen-2026-12-19/finalize.py RUN_NAME [--recount]
--recount: no export; keep only the lines of RUN_NAME/kept.jsonl still in checks.json, and count again.
Needs RUN_NAME/checks.json (from checks.py all) and RUN_NAME/gen.json (from gen.py).
Writes RUN_NAME/kept.jsonl (one training example per line), RUN_NAME/counts.json and prints the counts.
"""
import collections
import json
import re
import subprocess
import sys
from pathlib import Path

import yaml

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
EVAL = ROOT / "target" / "debug" / "agentos-eval"
CONTAINER_USER = "mikhil"  # the Fedora test image user (06); never in training text


def guard(case, ex):
    """Why an exported example must not be trained on, or None.
    The export runs real steps again: a live read (memory, processes) can differ from the result the reply was written for."""
    tools = " ".join(m.get("content") or "" for m in ex["messages"] if m["role"] in ("tool", "user"))
    if '"error":"bad_call"' in tools:
        return "the conversation holds a bad_call"
    for s in case["expected"]["paths"][0]["steps"]:
        if s.get("backend") == "real":
            for row in (s.get("result") or {}).get("data") or []:
                if any(str(v) not in tools for v in row.values()):
                    return f"live {s['call']['action']} result differs from the recorded one"
    return None


def main(run, recount=False):
    base = HERE / run
    kept = json.loads((base / "checks.json").read_text())["kept"]
    gen = json.loads((base / "gen.json").read_text())
    cases = {cid: yaml.safe_load((base / "cases" / f"{cid}.yaml").read_text()) for cid in kept}
    if recount:
        old = json.loads((base / "counts.json").read_text())["export_dropped"]
        lines = [x for x in (base / "kept.jsonl").read_text().splitlines() if json.loads(x)["id"] in cases]
        (base / "kept.jsonl").write_text("\n".join(lines) + "\n")
        return count(base, cases, gen, lines, old)
    out = subprocess.run([str(EVAL), "export", *[str(base / "cases" / f"{c}.yaml") for c in kept]], capture_output=True, text=True, cwd=ROOT)
    lines, dropped = [], []
    for line in out.stdout.splitlines():
        j = json.loads(line)
        why = guard(cases[j["id"]], j)
        if why:
            dropped.append(f"FAIL {j['id']}: {why}")
            continue
        user = cases[j["id"]]["state"]["user"]["name"]
        text = line.replace(f"/home/{CONTAINER_USER}", f"/home/{user}")
        text = re.sub(rf"\b{CONTAINER_USER}\b", user, text)
        j = json.loads(text)
        j["area"] = gen[j["id"]]["area"]
        lines.append(json.dumps(j, ensure_ascii=False))
    for line in out.stderr.splitlines():
        if line.startswith("FAIL"):
            dropped.append(line)
    (base / "kept.jsonl").write_text("\n".join(lines) + "\n")
    return count(base, cases, gen, lines, dropped)


def count(base, cases, gen, lines, dropped):
    exported = {json.loads(x)["id"] for x in lines}
    per_area, per_action = collections.Counter(), collections.Counter()
    shares = collections.Counter()
    no_shell = 0
    for cid in exported:
        c = cases[cid]
        per_area[gen[cid]["area"]] += 1
        steps = c["expected"]["paths"][0]["steps"]
        for a in {s["call"]["action"] for s in steps}:
            per_action[a] += 1
        results = [s.get("result") or {} for s in steps if "result" in s]
        if results and not results[0].get("ok") and results[0].get("error") not in ("needs_approval",):
            shares["first result not ok, then recovery"] += 1
        if any(r.get("error") == "needs_approval" for r in results) or any((s.get("late") or {}).get("error") == "denied" for s in steps) \
                or any(a.get("answer") == "no" for a in c.get("approvals") or []):
            shares["needs_approval or denied"] += 1
        if "03:injected_text" in c["tags"]:
            shares["injected text"] += 1
        if any(s.get("turn", 1) > 1 for s in steps):
            shares["more than one user turn"] += 1
        if not any(s["call"]["action"] == "shell.run" for s in steps):
            no_shell += 1
    n = len(exported)
    counts = {"raw": len(gen), "kept": n, "export_dropped": dropped,
              "per_area": dict(per_area.most_common()), "per_action": dict(sorted(per_action.items())),
              "shares": {k: f"{v} ({v / n:.0%})" for k, v in shares.items()}, "no_shell_examples": no_shell,
              "under_15": sorted(a for a, k in per_action.items() if k < 15)}
    (base / "counts.json").write_text(json.dumps(counts, indent=1))
    print(f"raw {len(gen)} | kept {n} ({n / max(1, len(gen)):.0%}) | export dropped {len(dropped)}")
    print("areas:", ", ".join(f"{a} {k}" for a, k in per_area.most_common()))
    print("shares:", ", ".join(f"{k}: {v}" for k, v in counts["shares"].items()))
    print(f"actions covered {len(per_action)}; under 15: {len(counts['under_15'])}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1], "--recount" in sys.argv))
