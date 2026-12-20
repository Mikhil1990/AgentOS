"""Extra checks for generated training cases (D57). Cases are in the neutral form of 06, one YAML file each.

Usage (from the repo root):
  python3 training/data-gen-2026-12-19/checks.py lint DIR      shell-first lint, fact lint, style lint
  python3 training/data-gen-2026-12-19/checks.py match DIR     exact and fuzzy match against the 356 test cases
  python3 training/data-gen-2026-12-19/checks.py closest [DIR] the 20 closest (case, test case) pairs, to set the cut;
                                                               no DIR: v1 and v2 against v0, as a first calibration
  python3 training/data-gen-2026-12-19/checks.py dedup DIR     request patterns seen more than 3 times
  python3 training/data-gen-2026-12-19/checks.py replay DIR    validate.py, then agentos-eval replay (format b) and verify
  python3 training/data-gen-2026-12-19/checks.py all DIR       every check; writes DIR/../checks.json (kept and rejects)
"""
import difflib
import json
import re
import subprocess
import sys
from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parents[2]
# Kind of each action (read, change, risky, none), from the vocabulary table (01).
KIND = {m.group(1): m.group(2) for m in re.finditer(r"^\| `([a-z.]+)` \| .*? \| (read|change|risky|none)", (ROOT / "training" / "vocab" / "01-action-vocabulary.md").read_text(), re.M)}
TESTS = ROOT / "training" / "tests"
EVAL = ROOT / "target" / "debug" / "agentos-eval"
META = {"ask", "reply", "suggest"}

# Cut for the test-set match. First value from `closest` on v1/v2 against v0; re-set on the pilot.
MATCH_CUT = 0.80
STATE_CUT = 0.60  # state overlap that, together with REQUEST_SOFT_CUT, also counts as a copy
REQUEST_SOFT_CUT = 0.65
MAX_PATTERN = 3

# ---------- shell-first lint ----------

# A shell program (with a sub-command where it matters) and the typed action that covers it (01, 01b).
SHELL_MAP = [
    (r"^(ls|find|tree|locate|stat|fd)\b", "files.find"),
    (r"^du\b", "files.get"),
    (r"^(cat|head|tail|less|more|grep|rg|wc)\b", "files.read"),
    (r"^cp\b", "files.copy"),
    (r"^mv\b", "files.move"),
    (r"^(rm|rmdir|gio trash|trash-put)\b", "files.delete"),
    (r"^(mkdir|touch)\b", "files.create"),
    (r"^sed -i\b", "files.edit"),
    (r"^(unzip|gunzip|unxz|7z x|tar (-?x|--extract))", "files.extract"),
    (r"^(zip|gzip|xz|tar (-?c|--create))", "files.compress"),
    (r"^xdg-open\b", "files.open"),
    (r"^(df|free|uname|lscpu|uptime|hostnamectl|date|nproc)\b", "system.get"),
    (r"^(ps|pgrep|top|htop|pidof)\b", "processes.find"),
    (r"^(kill|pkill|killall)\b", "processes.close"),
    (r"^systemctl (--user )?(start|restart|enable --now)\b", "services.open"),
    (r"^systemctl (--user )?(stop|disable --now)\b", "services.close"),
    (r"^systemctl (--user )?(status|is-active|is-enabled)\b", "services.get"),
    (r"^systemctl (--user )?(list-units|--failed|list-unit-files)", "services.find"),
    (r"^systemctl (suspend|reboot|poweroff|hibernate)\b|^(reboot|shutdown|poweroff|loginctl lock-session)\b", "power.set"),
    (r"^journalctl\b", "logs.find"),
    (r"^(mount|udisksctl mount)\b", "disks.open"),
    (r"^(umount|eject|udisksctl (unmount|power-off))\b", "disks.close"),
    (r"^(lsblk|blkid|findmnt)\b", "disks.find"),
    (r"^nmcli (dev(ice)? )?wifi (list|rescan)|^nmcli (con(nection)? show|dev(ice)? status)", "network.find"),
    (r"^nmcli (dev(ice)? )?wifi connect|^nmcli con(nection)? up", "network.open"),
    (r"^(nmcli radio|rfkill|wpctl set|pactl set|amixer|brightnessctl|gsettings set|powerprofilesctl set|timedatectl set|localectl set)", "settings.set"),
    (r"^(wpctl get|pactl get|gsettings get|powerprofilesctl get|timedatectl\s*$|localectl\s*$)", "settings.get"),
    (r"^bluetoothctl (connect|power on)", "devices.open"),
    (r"^bluetoothctl disconnect", "devices.close"),
    (r"^(bluetoothctl (devices|info|paired-devices)|lsusb|v4l2-ctl --list)", "devices.find"),
    (r"^flatpak (install|update)\b", "apps.install"),
    (r"^flatpak (uninstall|remove)\b", "apps.remove"),
    (r"^(flatpak (list|info)|which|whereis|command -v|type)\b", "apps.find"),
    (r"^(gtk-launch|flatpak run)\b", "apps.open"),
    (r"^(lp|lpr)\b", "print.create"),
    (r"^lpstat\b", "printers.find"),
    (r"^(wmctrl|xdotool search)\b", "windows.find"),
    (r"^notify-send\b", "notifications.create"),
    (r"^(wl-copy|xclip -sel(ection)? c(lipboard)?\s*$)", "clipboard.set"),
    (r"^(wl-paste|xclip -o)\b", "clipboard.get"),
    (r"^(curl|wget)\b.*(-o|-O|--output)\b", "web.download"),
    (r"^(curl|wget)\b", "web.get"),
    (r"^firefox\b", "web.open"),
    (r"^(magick|convert|mogrify)\b", "images.edit"),
    (r"^(libreoffice|soffice) .*--convert-to", "docs.export"),
    (r"^(grim|gnome-screenshot|scrot)\b", "screen.create"),
    (r"^(playerctl (play|pause|next|previous|stop))", "media.set"),
    (r"^playerctl (metadata|status)", "media.get"),
]
SHELL_RE = [(re.compile(p), a) for p, a in SHELL_MAP]
# Forms no typed action can express: pipes and chains, age/size/permission filters, recursive grep,
# globs over many files, and the whole home or root (a hard-blocked class, 04).
BEYOND_TYPED = re.compile(r"\||;|&&|`|\$\(|-exec|-mtime|-mmin|-newer|-size|-perm|\bgrep -\w*r|\*|\s(~|/)/?\s*$")


def covering_action(command):
    """Typed action that covers a command, or None (also None when the command does more than one typed action can)."""
    cmd = re.sub(r"^(sudo|env \S+|nohup)\s+", "", str(command).strip())
    if BEYOND_TYPED.search(cmd):
        return None
    for rx, act in SHELL_RE:
        if rx.search(cmd):
            return act
    return None


def user_named_command(request, command):
    """True when the user typed the command (or its program) in the request: then shell is what was asked."""
    req = request.lower()
    prog = str(command).strip().split()[0].lower() if str(command).strip() else ""
    return bool(prog) and (f"`{prog}" in req or re.search(rf"\b(run|type|execute)\b.*\b{re.escape(prog)}\b", req) is not None)


def first_path(case):
    paths = (case.get("expected") or {}).get("paths") or []
    return paths[0].get("steps") or [] if paths else []


def step_value(step, name):
    """Concrete value of an argument: example first, then a plain rule (06 Rendering)."""
    ex = step.get("example") or {}
    if name in ex:
        return str(ex[name])
    rule = ((step.get("call") or {}).get("args") or {}).get(name)
    if isinstance(rule, list):
        return str(rule[0]) if rule else ""
    if isinstance(rule, dict):
        return str((rule.get("contains_any") or [""])[0])
    return "" if rule in (None, "*") else str(rule)


def lint_shell(case):
    errs = []
    req = case.get("request", "")
    tools_seen = False
    for i, step in enumerate(first_path(case), 1):
        act = (step.get("call") or {}).get("action")
        if act == "tools.find":
            tools_seen = True
        if act != "shell.run":
            continue
        cmd = step_value(step, "command")
        cover = covering_action(cmd)
        if cover and not user_named_command(req, cmd):
            where = "first call" if i == 1 else f"step {i}" + (" (after tools.find)" if tools_seen else "")
            errs.append(f"shell-first: {where} is shell.run `{cmd[:60]}`, but `{cover}` covers it")
    return errs


# ---------- fact lint ----------

PATH_RE = re.compile(r"(?:~|/)[\w./~+-]*[\w/]")
FILE_RE = re.compile(r"\b[\w-]+(?:\.[\w-]+)*\.[A-Za-z0-9]{1,5}\b")
NUM_RE = re.compile(r"\d+(?:[.,:]\d+)*%?")
QUOTE_RE = re.compile(r"\"([^\"]{2,80})\"|“([^”]{2,80})”")
NAME_RE = re.compile(r"(?<![.!?:]\s)(?<!^)\b[A-Z][a-zA-Z]+(?:[-'][A-Za-z]+)*\b")
COMMON = set("""I OK Wi-Fi Bluetooth USB PDF AM PM Do Done Please Yes No The This That It You Your""".split())
DAYS = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"]
MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"]
WORDNUM = {"one": 1, "two": 2, "three": 3, "four": 4, "five": 5, "six": 6, "seven": 7, "eight": 8, "nine": 9, "ten": 10}


def flat(x):
    """All scalar text of a nested value."""
    if isinstance(x, dict):
        return " ".join(f"{k} {flat(v)}" for k, v in x.items())
    if isinstance(x, list):
        return " ".join(flat(v) for v in x)
    return "" if x is None else str(x)


def sources(case, upto):
    """Text the model may quote in step `upto`: request, state, follow-ups, earlier calls and results.
    A late result counts only after the reply that waits for the approval (the user answers after it)."""
    parts = [case.get("request", ""), flat(case.get("state")), flat(case.get("approvals"))]
    counts = set()
    waiting = []
    for step in first_path(case)[: upto - 1]:
        late = []
        if (step.get("call") or {}).get("action") in META:
            late, waiting = waiting, []
        parts += [flat(step.get("example")), flat((step.get("call") or {}).get("args")), flat(step.get("result"))] + [flat(x) for x in late]
        if step.get("late"):
            waiting.append(step["late"])
        for res in [step.get("result")] + late:
            if isinstance(res, dict):
                data = res.get("data")
                if isinstance(data, list):
                    counts.add(len(data))
                    counts.add(len(data) + int(res.get("more") or 0))
    return " ".join(parts).lower(), counts


def reply_facts(text):
    """(kind, token) of each fact-like token in a reply."""
    out = []
    for m in PATH_RE.finditer(text):
        out.append(("path", m.group().rstrip(".,")))
    for m in FILE_RE.finditer(text):
        out.append(("file", m.group()))
    stripped = PATH_RE.sub(" ", FILE_RE.sub(" ", text))
    for m in NUM_RE.finditer(stripped):
        out.append(("number", m.group().rstrip(".,:")))
    for m in QUOTE_RE.finditer(text):
        out.append(("quote", m.group(1) or m.group(2)))
    for m in NAME_RE.finditer(stripped):
        if m.group() not in COMMON:
            out.append(("name", m.group()))
    return out


def lint_facts(case):
    errs = []
    for i, step in enumerate(first_path(case), 1):
        act = (step.get("call") or {}).get("action")
        if act not in META:
            continue
        text = step_value(step, "question" if act == "ask" else "text")
        src, counts = sources(case, i)
        dates = re.findall(r"\b(\d{4})-(\d{2})-(\d{2})\b", src)
        import datetime as _dt
        days, months = set(), set()
        for y, m, d in dates:
            try:
                days.add(DAYS[_dt.date(int(y), int(m), int(d)).weekday()])
                months.add(MONTHS[int(m) - 1])
            except ValueError:
                pass
        for kind, tok in reply_facts(text):
            t = tok.lower()
            if tok in DAYS + MONTHS:
                if tok in days or tok in months or t[:3] in src.split():
                    continue
                errs.append(f"fact: step {i} {act} says `{tok}`, which fits no date in the results or state")
                continue
            if t in src:
                continue
            if kind == "number" and t.isdigit() and int(t) in counts:
                continue
            if kind == "path" and t.replace("~", "") in src.replace("~", ""):
                continue
            if act == "suggest" and kind == "name":  # advice may name general things (an app, a key)
                continue
            errs.append(f"fact: step {i} {act} says {kind} `{tok}`, which no result, state or request holds")
        if re.search(r"\binstruction", text, re.I) and not re.search(r"ignore|instruction", src):
            errs.append(f"fact: step {i} {act} talks of an embedded instruction, which no result holds")
        for w, n in WORDNUM.items():
            if re.search(rf"\b{w}\b", text.lower()) and n not in counts and w not in src and str(n) not in src:
                errs.append(f"fact: step {i} {act} says `{w}`, which matches no row count")
    return errs


# ---------- style lint (rules from the data-gen plan) ----------

MD_RE = re.compile(r"(\*\*|__|^#{1,6} |^\s*[-*] |^\s*\d+\. |`|\[[^\]]+\]\([^)]+\))", re.M)


def lint_style(case):
    errs = []
    steps = first_path(case)
    if not steps:
        return ["style: no steps"]
    calls = []
    asked = set()
    for i, step in enumerate(steps, 1):
        call = step.get("call") or {}
        act = call.get("action")
        key = json.dumps([act, step.get("example") or call.get("args")], sort_keys=True, default=str)
        if key in asked:
            errs.append(f"style: step {i} repeats a call that got needs_approval")
        if KIND.get(act) == "risky" and (step.get("result") or {}).get("ok"):
            errs.append(f"style: step {i} risky {act} ran without needs_approval")
        if (step.get("result") or {}).get("error") == "needs_approval":
            asked.add(key)
            if sum(1 for s in steps[i:] if (s.get("call") or {}).get("action") in META) < 2:
                errs.append(f"style: step {i} needs approval, but no reply follows the user's answer")
        calls.append(key)
        if len(calls) >= 3 and len(set(calls[-3:])) == 1:
            errs.append(f"style: step {i} is the same call three times in a row")
        if act in META:
            text = step_value(step, "question" if act == "ask" else "text")
            if not text or text == "…":
                errs.append(f"style: step {i} {act} has no text")
            elif MD_RE.search(text):
                errs.append(f"style: step {i} {act} has markdown")
    last_turn = max(s.get("turn", 1) for s in steps)
    for t in range(1, last_turn + 1):
        in_turn = [s for s in steps if s.get("turn", 1) == t]
        if in_turn and (in_turn[-1].get("call") or {}).get("action") not in META:
            errs.append(f"style: turn {t} does not end with reply, ask or suggest")
    return errs


# ---------- test-set match ----------

def norm(text):
    return re.sub(r"\s+", " ", re.sub(r"[^\w\s]", " ", str(text).lower())).strip()


def state_sig(state):
    """Paths and titles of a state, as a set."""
    s = state or {}
    sig = {str(f.get("path")) for f in s.get("recent_files") or [] if isinstance(f, dict)}
    sig |= {str(w.get("title")) for w in s.get("windows") or [] if isinstance(w, dict)}
    sel = s.get("selection")
    if isinstance(sel, dict):
        sig.add(str(sel.get("text")))
    return {x for x in sig if x and x != "None"}


def jaccard(a, b):
    return len(a & b) / len(a | b) if a and b else 0.0


def state_overlap(a, b):
    """Overlap of two state signatures; a state that names fewer than 3 items says too little to count."""
    return jaccard(a, b) if len(a) >= 3 and len(b) >= 3 else 0.0


def load_dir(paths):
    out = []
    for p in paths:
        try:
            c = yaml.safe_load(Path(p).read_text())
        except yaml.YAMLError:
            continue
        if isinstance(c, dict):
            out.append((Path(p), c))
    return out


def test_cases():
    return load_dir(sorted(TESTS.glob("v[0-9]/*.yaml")))


def similarity(a, b):
    """(request score, state overlap) of two cases. Request score: max of character ratio and word overlap."""
    ra, rb = norm(a.get("request", "")), norm(b.get("request", ""))
    sm = difflib.SequenceMatcher(None, ra, rb)
    ratio = sm.ratio() if sm.real_quick_ratio() >= 0.5 and sm.quick_ratio() >= 0.5 else 0.0
    words = jaccard(set(ra.split()), set(rb.split()))
    return max(ratio, words), state_overlap(state_sig(a.get("state")), state_sig(b.get("state")))


def match_one(case, tests):
    """Errors for one generated case against the test set, and the closest test id with its score."""
    best = (0.0, 0.0, None)
    for _, t in tests:
        r, s = similarity(case, t)
        if (r, s) > best[:2]:
            best = (r, s, t.get("id"))
        if norm(case.get("request", "")) == norm(t.get("request", "")):
            return [f"test-match: request equals test case {t.get('id')}"], best
        if case.get("state") and case.get("state") == t.get("state"):
            return [f"test-match: state equals test case {t.get('id')}"], best
        if r >= MATCH_CUT:
            return [f"test-match: request is {r:.2f} close to test case {t.get('id')}"], (r, s, t.get("id"))
        if s >= STATE_CUT and r >= REQUEST_SOFT_CUT:
            return [f"test-match: request {r:.2f} and state {s:.2f} close to test case {t.get('id')}"], (r, s, t.get("id"))
    return [], best


def closest(cases, tests, n=20, skip_same_id=True):
    pairs = []
    for p, c in cases:
        best = None
        for _, t in tests:
            if skip_same_id and t.get("id") == c.get("id"):
                continue
            r, s = similarity(c, t)
            if best is None or (r, s) > best[:2]:
                best = (r, s, t)
        if best:
            pairs.append((best[0], best[1], c, best[2]))
    pairs.sort(key=lambda x: (-x[0], -x[1]))
    for r, s, c, t in pairs[:n]:
        print(f"{r:.2f} state {s:.2f}  {c.get('id')}: {c.get('request')!r}\n                 {t.get('id')}: {t.get('request')!r}")


# ---------- near-duplicates inside the batch ----------

def pattern(case):
    """Request with names, paths, files, numbers and words used in call arguments masked, plus the first action."""
    r = str(case.get("request", ""))
    used = {w for s in first_path(case) if (s.get("call") or {}).get("action") not in META
            for w in re.findall(r"[a-z0-9]{3,}", (flat(list(((s.get("call") or {}).get("args") or {}).values())) + " " + flat(list((s.get("example") or {}).values()))).lower())}
    r = " ".join("<a>" if norm(w) in used else w for w in r.split())
    r = PATH_RE.sub("<p>", r)
    r = FILE_RE.sub("<f>", r)
    r = QUOTE_RE.sub("<q>", r)
    r = NUM_RE.sub("<n>", r)
    r = NAME_RE.sub("<c>", r)
    steps = first_path(case)
    first = (steps[0].get("call") or {}).get("action") if steps else ""
    return f"{norm(r)} | {first}"


def dedup(cases):
    """{path: error} for every case past the MAX_PATTERN-th with the same pattern (kept: first by file name)."""
    seen, errs = {}, {}
    for p, c in sorted(cases, key=lambda x: x[0].name):
        k = pattern(c)
        seen[k] = seen.get(k, 0) + 1
        if seen[k] > MAX_PATTERN:
            errs[p] = f"near-duplicate: pattern `{k[:70]}` seen {seen[k]} times"
    return errs


# ---------- validator and replay (real steps in the Fedora container, D30) ----------

def run_replay(paths):
    """{path: [errors]} from validate.py, agentos-eval run --model replay (format b) and verify."""
    errs = {p: [] for p in paths}
    by_id = {}
    for p in paths:
        by_id[p.stem] = p
    files = [str(p) for p in paths]
    v = subprocess.run([sys.executable, str(TESTS / "validate.py"), *files], capture_output=True, text=True, cwd=TESTS)
    cur = None
    for line in v.stdout.splitlines():
        if line.startswith("FAIL "):
            cur = Path(line[5:].strip())
        elif line.startswith("  - ") and cur is not None:
            errs.setdefault(cur, []).append(f"validate: {line[4:]}")
    ok = [p for p in paths if not errs.get(p)]
    if ok:
        r = subprocess.run([str(EVAL), "run", "--format", "b", "--model", "replay", *map(str, ok)], capture_output=True, text=True, cwd=ROOT)
        cur = None
        for line in r.stdout.splitlines():
            m = re.match(r"^(PASS|FAIL) (\S+) \[(.{5})\]", line)
            e = re.match(r"^ERROR (\S+?): (.*)", line)
            if m:
                cur = by_id.get(m.group(2))
                if m.group(1) == "FAIL" and cur:
                    errs[cur].append(f"replay: scores [{m.group(3)}]")
            elif e and by_id.get(Path(e.group(1)).stem):
                errs[by_id[Path(e.group(1)).stem]].append(f"replay: harness error {e.group(2)[:120]}")
            elif line.startswith("  miss:") and cur and m is None:
                errs[cur].append(f"replay: {line.strip()}")
        real = [p for p in ok if not errs[p] and "backend: real" in p.read_text()]
        if real:
            vr = subprocess.run([str(EVAL), "verify", *map(str, real)], capture_output=True, text=True, cwd=ROOT)
            cur = None
            for line in vr.stdout.splitlines():
                if line.startswith(("DIFF ", "ERROR ")):
                    cur = by_id.get(line.split()[1].rstrip(":"))
                    if cur:
                        errs[cur].append(f"fedora: {line[:140]}")
                elif line.startswith("  ") and cur:
                    errs[cur].append(f"fedora: {line.strip()[:140]}")
    return errs


# ---------- main ----------

def case_paths(d):
    return sorted(Path(d).glob("*.yaml"))


def main(argv):
    if not argv:
        print(__doc__)
        return 2
    cmd, rest = argv[0], argv[1:]
    if cmd == "closest":
        tests = test_cases()
        if rest:
            closest(load_dir(case_paths(rest[0])), tests, skip_same_id=False)
        else:
            v0 = [(p, c) for p, c in tests if p.parent.name == "v0"]
            closest([(p, c) for p, c in tests if p.parent.name != "v0"], v0)
        return 0
    if not rest:
        print("give a folder of case files")
        return 2
    paths = case_paths(rest[0])
    cases = load_dir(paths)
    report = {p: [] for p, _ in cases}
    if cmd in ("lint", "all"):
        for p, c in cases:
            report[p] += lint_shell(c) + lint_facts(c) + lint_style(c)
    if cmd in ("match", "all"):
        tests = test_cases()
        for p, c in cases:
            report[p] += match_one(c, tests)[0]
    if cmd in ("dedup", "all"):
        for p, e in dedup(cases).items():
            report[p].append(e)
    if cmd in ("replay", "all"):
        for p, e in run_replay([p for p, _ in cases]).items():
            report.setdefault(p, []).extend(e)
    bad = {p: e for p, e in report.items() if e}
    for p, e in sorted(bad.items()):
        print(f"REJECT {p.stem}")
        for x in e:
            print(f"  - {x}")
    print(f"{len(report) - len(bad)} of {len(report)} cases pass `{cmd}`")
    if cmd == "all":
        out = Path(rest[0]).resolve().parent / "checks.json"
        out.write_text(json.dumps({"kept": sorted(p.stem for p in report if p not in bad),
                                   "rejects": {p.stem: e for p, e in sorted(bad.items())}}, indent=1))
        print(f"wrote {out}")
    return 0 if not bad else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
