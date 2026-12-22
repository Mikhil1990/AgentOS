"""Apply the lookup rule (D59) to the kept cases of 2026-12-19 and drop invented web addresses. No model calls.
Rule: a target given only by description is looked up first; an exact name is acted on at once.
Usage (repo root): python3 training/data-gen-2026-12-21/fix.py   -> old/cases/, old/gen.json"""
import collections, json, re, sys
from pathlib import Path
import yaml

HERE = Path(__file__).resolve().parent
OLD = HERE.parent / "data-gen-2026-12-19"
sys.path.insert(0, str(OLD))
import gen  # noqa: E402

DESCRIBED = {d: {p: (full, extra) for p, full, extra in gen.NAMED[d][4]} for d in ("devices", "disks", "network")}
DESCRIBED["services"] = {p: (full, extra) for p, full, extra in gen.NAMED["services"][4] if p in ("ssh server", "printing service")}
# A reply that still tells of the removed guess.
TOLD = re.compile(r"(?i)by that name|at first|first (lookup|try|attempt)|not (be )?found|did ?n[o']t (match|find)|could ?n[o']t find|was ?n[o']t found|no \w+( \w+)? (named|called)")
# Pages that do not exist, or a search phrase used as an address (hand read of all 60).
MADE_UP = ("?q=coolkey", "fedora-silverblue/podman", "evolution-calendar", "release.gnome.org/49", "fedora docs quick docs")


def invented_url(c, steps):
    seen = json.dumps([c["request"], c["state"], [s.get("result") for s in steps]])
    for s in steps:
        a, u = s["call"]["action"], s["call"]["args"].get("url")
        if a == "bookmarks.create" and u and u not in seen:
            return True
        if a == "web.open" and u and any(m in u for m in MADE_UP):
            return True
    return False


def described(steps):
    """(domain, arg, plain) when the first call changes a target the user only described."""
    call = steps[0]["call"]
    domain, verb = call["action"].split(".")[0], call["action"].split(".")[-1]
    if domain not in DESCRIBED or verb not in ("open", "close"):
        return None
    arg = gen.NAMED[domain][2]
    plain = call["args"].get(arg)
    return (domain, arg, plain) if plain in DESCRIBED[domain] else None


def look_first(c, steps, domain, arg, plain):
    """Return the kind of rewrite done. Edits steps in place."""
    action, first = steps[0]["call"]["action"], steps[0].get("result") or {}
    find, pre = gen.NAMED[domain][1], gen.NAMED[domain][3]
    word = plain.split()[0] if domain == "services" else plain.split()[-1]
    if first.get("error") == "not_found":  # old path: guess, fail, find, act -> find, act
        assert steps[1]["call"]["action"] == find
        del steps[0]
        c["tags"] = [t for t in c["tags"] if t != "03:no_match"]
        kind = "guess removed"
    elif first.get("error") == "ambiguous":  # old path: guess, two rows, ask -> find (two rows), ask
        steps[0] = {"call": {"action": find, "args": {"query": word}}, "backend": "sim", "result": {"ok": True, "data": first["data"]}}
        kind = "find then ask"
    else:
        full, extra = DESCRIBED[domain][plain]
        h = f"{pre}1"
        state = {"devices": ("available", "connected"), "disks": ("unmounted", "mounted"), "network": ("available", "connected"),
                 "services": ("stopped", "running")}[domain][action.endswith("close")]
        gen.random.seed(c["id"])  # row_for draws the signal strength
        row = gen.row_for(domain, h, full, extra, state)
        for s in steps:
            if s["call"]["args"].get(arg) == plain:
                s["call"]["args"][arg] = h
        steps.insert(0, {"call": {"action": find, "args": {"query": word}}, "backend": "sim", "result": {"ok": True, "data": [row]}})
        kind = "find inserted"
    if find not in c["offered"]:
        c["offered"] = sorted(c["offered"] + [find])
    return kind


def main():
    out = HERE / "old" / "cases"
    out.mkdir(parents=True, exist_ok=True)
    areas, done, n = {}, collections.Counter(), collections.Counter()
    for run in ("main", "top"):
        areas |= json.loads((OLD / run / "gen.json").read_text())
    for line in (OLD / "kept-all.jsonl").read_text().splitlines():
        cid = json.loads(line)["id"]
        c = yaml.load((OLD / cid.split("-")[0] / "cases" / f"{cid}.yaml").read_text(), Loader=yaml.CSafeLoader)
        steps = c["expected"]["paths"][0]["steps"]
        if invented_url(c, steps):
            done["dropped: invented address"] += 1
            continue
        d = described(steps)
        if d:
            kind = look_first(c, steps, *d)
            if kind == "guess removed" and any(TOLD.search(str(s.get("example") or "")) for s in steps):
                done["dropped: reply tells of the guess"] += 1
                continue
            done[kind] += 1
            c["intent"] = gen.intent_of(steps)
        gen.dump(out / f"{cid}.yaml", c)
        n[cid] = 1
    (HERE / "old" / "gen.json").write_text(json.dumps({i: areas[i] for i in n}))
    print("cases", len(n), dict(done))


if __name__ == "__main__":
    main()
