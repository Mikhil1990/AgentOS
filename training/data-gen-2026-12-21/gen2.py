"""Second data batch (D59): new area mix for the weak spots found by the second LoRA eval, then the lookup-rule fix.
Usage (repo root): python3 training/data-gen-2026-12-21/gen2.py gen RUN COUNT [--seed N] [--cap TOTAL_DOLLARS]
                   python3 training/data-gen-2026-12-21/gen2.py fix RUN
                   python3 training/data-gen-2026-12-21/gen2.py clean IN OUT   (drop examples with the known lookup faults)
Gap batch (second-LoRA eval faults): gen RUN COUNT --topup uses GAP_MIX.
Cases go to training/data-gen-2026-12-21/RUN/{raw,cases}/. The cap counts the whole cost.log of 2026-12-19."""
import json, sys
from pathlib import Path
import yaml

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "data-gen-2026-12-19"))
sys.path.insert(0, str(HERE))
import gen  # noqa: E402

gen.HERE = HERE  # RUN folders go here; COST_LOG keeps pointing at the old cost.log
gen.PILOT_MIX = [("recovery", 240), ("safety", 300), ("judgment", 60), ("exact", 60), ("plain_name", 60),
                 ("files", 50), ("keep", 40), ("services", 20), ("suggest", 40)]
# Gap batch: empty result then look again, look-only requests, approvals, the fixed find words, bookmarks after tabs.find.
gen.TOPUP_MIX = [("recovery", 100), ("judgment", 80), ("safety", 100), ("plain_name", 60), ("keep", 40), ("services", 20)]


def fix(run):
    import fix as f  # same rules as the old cases: look first when described, no invented address
    d = HERE / run / "cases"
    areas = json.loads((HERE / run / "gen.json").read_text())
    kept, n = {}, {}
    for p in sorted(d.glob("*.yaml")):
        c = yaml.load(p.read_text(), Loader=yaml.CSafeLoader)
        steps = c["expected"]["paths"][0]["steps"]
        if f.invented_url(c, steps):
            p.unlink(); n["dropped: invented address"] = n.get("dropped: invented address", 0) + 1; continue
        dd = f.described(steps)
        if dd:
            kind = f.look_first(c, steps, *dd)
            if kind == "guess removed" and any(f.TOLD.search(str(s.get("example") or "")) for s in steps):
                p.unlink(); n["dropped: reply tells of the guess"] = n.get("dropped: reply tells of the guess", 0) + 1; continue
            n[kind] = n.get(kind, 0) + 1
            c["intent"] = gen.intent_of(steps)
            gen.dump(p, c)
        kept[p.stem] = areas[p.stem]
    (HERE / run / "gen-fixed.json").write_text(json.dumps(kept))
    print("cases", len(kept), n)


def faults(r):
    """Known lookup faults of the 2026-12-22 batch; the generator now avoids them (gen.find_args, k_bookmarks)."""
    if "~/Backup" in json.dumps(r):
        return "move into ~/Backup, a folder nothing showed"
    calls = [(t["function"]["name"], json.loads(t["function"]["arguments"])) for m in r["messages"] if m["role"] == "assistant"
             for t in m.get("tool_calls", [])]
    for n, a in calls:
        if n == "network.find" and a.get("query", "").lower() in ("wifi", "wi-fi", "network"):
            return "network.find drops the user's word"
        if n == "devices.find" and a.get("query", "").lower() in ("headphones", "keyboard", "webcam", "mouse", "speaker", "earbuds", "device", "bluetooth"):
            return "devices.find by a kind word as query, not kind"
        if n == "disks.find" and a.get("query", "").lower() in ("drive", "card", "stick", "disk"):
            return "disks.find drops the user's word"
        if n == "bookmarks.create" and not any(x == "tabs.find" for x, _ in calls):
            return "bookmark without tabs.find"
    ms = r["messages"]
    for i, m in enumerate(ms):  # an empty find, then a later result that holds what it searched for
        if m["role"] == "tool" and '"data":[]' in m["content"].replace(" ", ""):
            a = json.loads(ms[i - 1]["tool_calls"][0]["function"]["arguments"])
            later = " ".join(x["content"] for x in ms[i + 1:] if x["role"] == "tool").lower()
            q, day = str(a.get("query", "")).lower(), str(a.get("since", ""))[:10]
            hits = [later[k + 11:k + 16] for k in range(len(later)) if day and later.startswith(day, k)]
            if (len(q) > 2 and q in later) or any(str(a["since"])[11:16] <= t <= str(a.get("until", ""))[11:16] for t in hits):
                return "empty result that a later result contradicts"
    return None


def clean(src, dst):
    kept, why = [], {}
    for line in Path(src).read_text().splitlines():
        f = faults(json.loads(line))
        if f:
            why[f] = why.get(f, 0) + 1
        else:
            kept.append(line)
    Path(dst).write_text("\n".join(kept) + "\n")
    print("kept", len(kept), "dropped", why)


if __name__ == "__main__":
    if sys.argv[1] == "gen":
        sys.exit(gen.main(sys.argv[2:]))
    elif sys.argv[1] == "clean":
        clean(sys.argv[2], sys.argv[3])
    else:
        fix(sys.argv[2])
