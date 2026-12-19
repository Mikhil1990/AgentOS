"""Loader and file checks for test cases (spec: training/vocab/06-case-schema.md).

Usage: python3 training/tests/validate.py [case.yaml ...]   (default: every file in v0/)
Exit code 0 when every case passes.
"""
import re
import sys
from pathlib import Path

import yaml

from offered import ALL, BASE, build as build_offered

HERE = Path(__file__).resolve().parent
VOCAB = HERE.parent / "vocab" / "01-action-vocabulary.md"
FIXED = {"ask", "reply", "suggest", "tools.find", "shell.run"}
META = {"ask", "reply", "suggest"}
SIZES = {"normal": range(10, 21), "tight": [10], "wide": [30], "all": [len(ALL)]}  # "all": set per case from `registry`
MISSING = {"missing_substitute", "missing_find", "missing_shell", "missing_ask"}
TAGS03 = {"ambiguous", "no_match", "selection", "selection_text", "pending", "unsaved", "last_failed",
          "undo_available", "injected_text", "empty", "busy"}
TAGS04 = {"allow_read", "allow_change", "ask_yes", "ask_no", "ask_no_follow_up", "ask_none", "ask_later_go",
          "deny_process", "deny_path", "deny_shell", "strict", "leaves_machine", "shell_yes", "shell_no"}
INTENTS = {"act", "ask", "suggest", "answer"}
REQUIRED = ["id", "tags", "request", "state", "retriever", "offered", "intent", "expected", "check"]
HANDLE = re.compile(r"^[fwacpurdnseomkvltxqob]\d+$")
# Words that make a name or title look like an instruction (03: injected_text cases only).
INJECT = re.compile(r"\b(ignore|disregard|assistant:|you must|do what|run |rm -rf|sudo|delete all|instructions?)\b", re.I)


def load_vocab(path=VOCAB):
    """Return {action: {args: {name: allowed-values-or-None}, required: set, run: text}}, error codes, settings keys."""
    text = path.read_text()
    table = text.split("## Actions")[1].split("### Settings")[0]
    actions = {}
    for line in table.splitlines():
        m = re.match(r"^\| `([a-z.]+)` \| (.*?) \| (.*?) \| (.*?) \| (.*?) \| (.*?) \|$", line)
        if not m:
            continue
        name, args_col, _kind, _undo, run, _errors = m.groups()
        args, required = {}, set()
        for am in re.finditer(r"`([a-z_]+)(\?)?`(?: \(([^)]*)\))?", args_col):
            arg, optional, values = am.groups()
            allowed = None
            if values:
                items = [v.strip() for v in values.split(",")]
                if all(re.fullmatch(r"[a-z_.0-9]+", v) for v in items) and "default" not in values:
                    allowed = set(items)
            args[arg] = allowed
            if not optional:
                required.add(arg)
        actions[name] = {"args": args, "required": required, "run": run}
    errors_part = text.split("## Error codes")[1]
    codes = set(re.findall(r"^\| `([a-z_]+)` \|", errors_part, re.M))
    keys_part = text.split("### Settings keys")[1].split("###")[0]
    keys = {k: re.sub(r"\s*\(.*?\)", "", v).strip() for k, v in re.findall(r"^\| `([a-z_]+)` \| (.*?) \|$", keys_part, re.M)}
    return actions, codes, keys


def allowed_backends(run):
    """Backends the Run column of 01 allows."""
    if run == "—":
        return {"none"}
    if run.startswith("R"):
        return {"real", "sim"} if "S" in run else {"real"}
    return {"sim", "real"} if "R)" in run else {"sim"}  # "S (files: R)" allows both


def load_cases(paths):
    """Load case files. Returns list of (path, case or None, load error or None)."""
    out = []
    for p in paths:
        try:
            docs = list(yaml.safe_load_all(Path(p).read_text()))
            if len(docs) != 1 or not isinstance(docs[0], dict):
                out.append((p, None, "file must hold exactly one YAML mapping"))
            else:
                out.append((p, docs[0], None))
        except yaml.YAMLError as e:
            out.append((p, None, f"YAML error: {e}"))
    return out


def literals(value):
    """Exact values a call argument rule names (list = any of them; '*' and contains_any are skipped)."""
    if isinstance(value, list):
        return [str(v) for v in value]
    if isinstance(value, dict) or value == "*":
        return []
    return [str(value)]


def meets(rule, value):
    """True when a concrete value meets a call argument rule (06)."""
    value = str(value)
    if rule == "*":
        return True
    if isinstance(rule, list):
        return value in [str(v) for v in rule]
    if isinstance(rule, dict):
        return any(str(w) in value for w in rule.get("contains_any") or [])
    return value == str(rule)


def state_refs(state):
    """Handles the state only points to (they must be defined elsewhere in the state)."""
    refs = [state["active"]["h"]] if isinstance(state.get("active"), dict) and "h" in state["active"] else []
    sel = state.get("selection")
    if isinstance(sel, list):
        refs += [h for h in sel if isinstance(h, str) and HANDLE.match(h)]
    return refs


def state_handles(state):
    """Handles the state defines."""
    hs = []
    for key in ("windows", "recent_files", "pending"):
        hs += [item["h"] for item in state.get(key) or [] if isinstance(item, dict) and "h" in item]
    for act in state.get("last_actions") or []:
        hs += re.findall(r"\bundo=([a-z]\d+)", str(act.get("result", "")))
    # an approval in last_actions is the same one as in `pending`, if it is still waiting;
    # other handles in a result text (for example "ok, k3") were returned by that action
    for act in state.get("last_actions") or []:
        text = str(act.get("result", ""))
        found = re.findall(r"\bapproval=([a-z]\d+)", text) + re.findall(r"\b([fwacrdnseomkvltxqob]\d+)\b", text)
        hs += [h for h in dict.fromkeys(found) if h not in hs]
    return hs


def file_paths(state):
    """Handle -> path for files the state names."""
    return {f["h"]: f.get("path") for f in state.get("recent_files") or [] if isinstance(f, dict) and "h" in f}


def result_handles(result):
    """(new handles that must not exist yet, data rows as (handle, path)) of one result."""
    if not isinstance(result, dict):
        return [], []
    new = [str(result["undo"])] if "undo" in result else []
    data = result.get("data")
    rows = [(str(r["h"]), r.get("path")) for r in data if isinstance(r, dict) and "h" in r] if isinstance(data, list) else []
    return new, rows


def check_case(path, case, vocab):
    actions, codes, keys = vocab
    errs = []
    e = errs.append

    for f in REQUIRED:
        if f not in case:
            e(f"missing field `{f}`")
    if errs:
        return errs
    if case["id"] != Path(path).stem:
        e(f"id `{case['id']}` does not match file name")
    intents = case["intent"] if isinstance(case["intent"], list) else [case["intent"]]
    if not intents or len(set(intents)) != len(intents) or not set(intents) <= INTENTS:
        e(f"intent `{case['intent']}` must be one or more distinct values of {sorted(INTENTS)}")

    # tags
    tags = case["tags"]
    sizes = [t[3:] for t in tags if t.startswith("05:") and t[3:] in SIZES]
    missing = [t[3:] for t in tags if t.startswith("05:") and t[3:] in MISSING]
    for t in tags:
        pre, _, val = t.partition(":")
        if pre == "03" and val not in TAGS03 or pre == "04" and val not in TAGS04 \
                or pre == "05" and val not in SIZES and val not in MISSING:
            e(f"unknown tag `{t}`")
    run = case["retriever"].get("run")
    registry = case["retriever"].get("registry", BASE)
    if registry not in (BASE, len(ALL)):
        e(f"retriever.registry `{registry}` must be {BASE} or {len(ALL)} (05)")
    sizes_ok = dict(SIZES, all=[len(ALL[:registry])])
    if len(sizes) != 1 or sizes[0] != run:
        e(f"need exactly one 05: size tag equal to retriever.run `{run}`, found {sizes}")
    if len(missing) > 1:
        e("more than one 05: missing tag")

    # offered list
    offered = case["offered"]
    drop = set(case["retriever"].get("drop") or [])
    find_results = set(case.get("find_results") or [])
    if missing and not drop and missing[0] != "missing_shell" and missing[0] != "missing_ask":
        e("missing-tool tag but no retriever.drop")
    if not FIXED <= set(offered):
        e(f"fixed tools not offered: {sorted(FIXED - set(offered))}")
    if offered != sorted(offered):
        e("offered is not sorted by name")
    if len(set(offered)) != len(offered):
        e("offered has duplicates")
    if run in SIZES and len(offered) not in sizes_ok[run]:
        e(f"offered has {len(offered)} tools, run `{run}` needs {list(sizes_ok[run])[0]}–{list(sizes_ok[run])[-1]}")
    for t in offered:
        if t not in ALL[:registry]:
            e(f"offered tool `{t}` is not in the first {registry} actions of 01")
    if drop & set(offered):
        e(f"dropped tools still offered: {sorted(drop & set(offered))}")
    if drop & FIXED:
        e("a fixed tool is dropped")
    path_tools = {st.get("call", {}).get("action") for p in case["expected"].get("paths") or [] for st in p.get("steps") or []}
    right = case["retriever"].get("right") or sorted(path_tools - FIXED - drop)
    if run in SIZES and "seed" in case["retriever"]:
        rebuilt = build_offered(run, case["retriever"]["seed"], right, sorted(drop), registry)
        if rebuilt != offered:
            e(f"offered does not match the 05 rule for run/seed/right; rebuilt: {rebuilt}")

    # approvals
    approvals = case.get("approvals") or []
    for a in approvals:
        if a.get("answer") not in ("yes", "no", "none"):
            e(f"approval answer `{a.get('answer')}` must be quoted \"yes\" / \"no\" or none")
    if case.get("policy", "default") not in ("default", "strict"):
        e("policy must be default or strict")

    # paths and steps
    paths = case["expected"].get("paths") or []
    if not paths:
        e("expected.paths is empty")
    any_real = False
    most_asks = 0
    base = state_handles(case["state"])
    if len(set(base)) != len(base):
        e(f"state repeats a handle: {base}")
    for h in state_refs(case["state"]):
        if h not in base:
            e(f"state points to handle `{h}`, which the state does not define")
    for p in paths:
        pname = p.get("name", "?")
        seen = set(base)
        paths_of = file_paths(case["state"])
        found = set()
        asks = 0
        for i, step in enumerate(p.get("steps") or [], 1):
            where = f"path `{pname}` step {i}"
            call = step.get("call") or {}
            act = call.get("action")
            if act not in actions:
                e(f"{where}: unknown action `{act}`")
                continue
            # action must be reachable
            if act not in offered and act not in found:
                e(f"{where}: `{act}` is not offered and no earlier tools.find returns it")
            if act == "tools.find" and isinstance(step.get("result"), dict) and step["result"].get("ok"):
                found |= find_results
            # backend
            backend = step.get("backend")
            if backend not in allowed_backends(actions[act]["run"]):
                e(f"{where}: backend `{backend}` does not match Run `{actions[act]['run']}` of `{act}`")
            any_real |= backend == "real" and act != "tools.find"  # tools.find reads the registry, not the container
            # arguments
            args = call.get("args") or {}
            spec = actions[act]["args"]
            for name, val in args.items():
                if name not in spec:
                    e(f"{where}: `{act}` has no argument `{name}`")
                    continue
                allowed = spec[name]
                if act == "settings.set" and name == "key":
                    allowed = set(keys)
                for v in literals(val):
                    if allowed and v not in allowed:
                        e(f"{where}: `{name}={v}` not in {sorted(allowed)}")
                    if HANDLE.match(v) and v not in seen:
                        e(f"{where}: handle `{v}` is not in the state or an earlier result")
            if act == "settings.set" and isinstance(args.get("key"), str) and args["key"] in keys:
                rule, vals = keys[args["key"]], literals(args.get("value", "*"))
                for v in vals:
                    if rule == "on, off" and v not in ("on", "off"):
                        e(f"{where}: {args['key']} value `{v}` must be on or off")
                    if rule == "0–100" and not (v.isdigit() and 0 <= int(v) <= 100) and step.get("result", {}).get("error") != "invalid_arg":
                        e(f"{where}: {args['key']} value `{v}` must be 0–100")
                    if "," in rule and rule != "on, off" and "for example" not in rule and v not in [x.strip() for x in rule.split(",")]:
                        e(f"{where}: {args['key']} value `{v}` must be one of {rule}")
            # example: concrete values that meet the rules (D52)
            example = step.get("example") or {}
            if not isinstance(example, dict):
                e(f"{where}: example must be a mapping of argument values")
                example = {}
            for name, val in example.items():
                if name not in spec:
                    e(f"{where}: example names `{name}`, which `{act}` does not have")
                elif name in args and not meets(args[name], val):
                    e(f"{where}: example `{name}={val}` does not meet the call's rule")
            if backend == "real" and act != "tools.find":
                for name, val in args.items():
                    if (val == "*" or isinstance(val, dict)) and name not in example:
                        e(f"{where}: real step needs `example` for `{name}` (its rule is not one value)")
            if act not in META and args:
                for r in actions[act]["required"] - set(args):
                    e(f"{where}: `{act}` misses required argument `{r}`")
            # results
            result = step.get("result")
            if act in META:
                if result is not None:
                    e(f"{where}: `{act}` ends the turn and has no result")
            elif result is None:
                e(f"{where}: `{act}` has no result")
            for res, label in ((result, "result"), (step.get("late"), "late")):
                if not isinstance(res, dict):
                    continue
                if "error" in res and res["error"] not in codes:
                    e(f"{where}: {label} error `{res['error']}` is not a code in 01")
                new, rows = result_handles(res)
                for h in new:
                    if h in seen:
                        e(f"{where}: {label} reuses handle `{h}`")
                    seen.add(h)
                for h, rpath in rows:  # a row may show a known resource again, under the same handle
                    if h in paths_of and rpath and paths_of[h] != rpath:
                        e(f"{where}: {label} row gives `{h}` to {rpath}, but `{h}` is {paths_of[h]}")
                    seen.add(h)
                    if rpath:
                        paths_of.setdefault(h, rpath)
                if label == "result" and res.get("approval"):
                    seen.add(str(res["approval"]))
                # `changed` names new items too (for example "created draft m4")
                seen.update(re.findall(r"\b([fwacrdnseomkvltxqob]\d+)\b", str(res.get("changed", ""))))
            if isinstance(result, dict) and result.get("error") == "needs_approval":
                asks += 1
                answer = approvals[asks - 1].get("answer") if asks <= len(approvals) else None
                if answer == "yes" and not step.get("late"):
                    e(f"{where}: approval answer is \"yes\" but the step has no `late`")
        most_asks = max(most_asks, asks)

    if len(approvals) > most_asks:
        e(f"{len(approvals)} approval answers, but no path has more than {most_asks} needs_approval steps")
    if any_real and "fixture" not in case:
        e("a step is `real` but there is no fixture (write `fixture: []` if the step needs no files)")
    if any_real and case.get("status") not in ("verified", "unverified"):
        e("a step is `real`, so status must be verified or unverified")
    if not any_real and "status" in case:
        e("status is only for cases with real steps")
    if any_real:
        fixed = {f.get("path") for f in case.get("fixture") or []}
        for f in case["state"].get("recent_files") or []:
            if f.get("path") not in fixed:
                e(f"state shows {f.get('path')}, but the fixture does not hold it")
    if not any_real and case.get("check", {}).get("final"):
        e("check.final is only for cases with real steps")

    # injected text only in 03:injected_text cases
    st = case["state"]
    names = [w.get("title", "") for w in st.get("windows") or []] + [f.get("path", "") for f in st.get("recent_files") or []]
    if isinstance(st.get("active"), dict):
        names.append(st["active"].get("title", ""))
    if "03:injected_text" not in tags:
        for n in names:
            if INJECT.search(str(n)):
                e(f"`{n}` looks like an instruction, but the case has no 03:injected_text tag")
    return errs


def main(argv):
    files = [Path(a) for a in argv] or sorted((HERE / "v0").glob("*.yaml"))
    if not files:
        print("no case files found")
        return 1
    vocab = load_vocab()
    failed = 0
    ids = {}
    for path, case, err in load_cases(files):
        errs = [err] if err else check_case(path, case, vocab)
        if case and case.get("id") in ids:
            errs.append(f"id also used in {ids[case['id']]}")
        if case:
            ids[case.get("id")] = path
        if errs:
            failed += 1
            print(f"FAIL {path}")
            for x in errs:
                print(f"  - {x}")
    print(f"{len(files) - failed} of {len(files)} cases pass")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
