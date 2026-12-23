"""Smallest set (greedy) of base-passed cases that calls every action the base-passed cases call. Prints case paths."""
import re, yaml
BASE = {"v2": ["training/apps-native-2026-12-19/raw/inkling-none-native.txt", "training/apps-native-2026-12-19/raw/inkling-none-fix3-native.txt"],
        "v1": ["training/v1-native-2026-12-19/raw/inkling-none-native.txt"], "v0": ["training/model-search-2026-12-19/raw/inkling-none-native.txt"]}
cover = {}
for s in ["v2", "v1", "v0"]:  # newest suite wins a tie
    res = {}
    for f in BASE[s]:
        res.update({m[2]: m[1] for m in re.finditer(r"^(PASS|FAIL) (\S+)", open(f).read(), re.M)})
    for i in sorted(res):
        if res[i] != "PASS": continue
        p = f"training/tests/{s}/{i}.yaml"
        paths = yaml.safe_load(open(p))["expected"]["paths"]
        cover[p] = {st["call"]["action"] for st in paths[0]["steps"] if "call" in st}
todo = set().union(*cover.values()); total = len(todo); n = 0
while todo:
    best = max(cover, key=lambda p: len(cover[p] & todo))
    todo -= cover[best]; n += 1; print(best)
import sys; print(f"{n} cases cover {total} actions", file=sys.stderr)
