"""Build an `offered` list by the rule in training/vocab/05-tool-retriever.md (used for test set v0).
Usage: python3 offered.py RUN SEED right1,right2 [drop1,drop2] [REGISTRY]"""
import random, re, sys
from pathlib import Path

V = (Path(__file__).resolve().parent.parent / "vocab" / "01-action-vocabulary.md").read_text()
ALL = re.findall(r"^\| `([a-z.]+)` \|", V.split("## Actions")[1].split("### Settings")[0], re.M)
BASE = 86  # registry of the cases built before D55 (05, `registry`)
FIXED = ["ask", "reply", "suggest", "tools.find", "shell.run"]
POPULAR = ["files.find", "files.open", "apps.open", "windows.focus", "settings.set", "system.get",
           "web.open", "email.find", "calendar.find", "reminders.create"]


def build(run, seed, right, drop=(), registry=BASE):
    reg = ALL[:registry]
    rng = random.Random(seed)
    n = {"tight": 10, "wide": 30, "all": len(reg)}.get(run) or rng.randint(10, 20)
    shown = [t for t in right if t not in drop and t not in FIXED]
    if run == "all":
        return sorted(t for t in reg if t not in drop)
    slots = n - 5 - len(shown)
    banned = set(FIXED) | set(right) | set(drop)
    dom = {t.split(".")[0] for t in shown + list(drop)}
    verbs = {t.partition(".")[2] for t in shown + list(drop)}
    pools = [
        sorted(t for t in reg if t.split(".")[0] in dom and t not in banned),
        sorted(t for t in reg if t.partition(".")[2] in verbs and t.split(".")[0] not in dom and t not in banned),
        [t for t in POPULAR if t not in banned],
    ]
    want = [int(slots * 0.4), int(slots * 0.3)]
    want.append(slots - sum(want))
    picked, carry = [], 0
    for pool, k in zip(pools, want):
        pool = [t for t in pool if t not in picked]
        rng.shuffle(pool)
        take = pool[: k + carry]
        carry = k + carry - len(take)
        picked += take
    rest = [t for t in reg if t not in banned and t not in picked]
    rng.shuffle(rest)
    picked += rest[:carry]
    return sorted(FIXED + shown + picked)


if __name__ == "__main__":
    run, seed, right = sys.argv[1], int(sys.argv[2]), sys.argv[3].split(",")
    drop = sys.argv[4].split(",") if len(sys.argv) > 4 and sys.argv[4] else []
    registry = int(sys.argv[5]) if len(sys.argv) > 5 else BASE
    print("[" + ", ".join(build(run, seed, right, drop, registry)) + "]")
