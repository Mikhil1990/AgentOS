# Compares the native runs of Granite and Inkling on the 60 v2 app cases (D55): scores, scores by app group,
# paired wins, and the tool-call habits of the model-search report. Run from the repo root.
import collections, glob, math, os, re, sys, yaml
D = "training/apps-native-2026-12-19"; sys.argv = ["x", D + "/raw", "training/tests/v2"]
exec(open("training/baseline-2026-12-14/scripts/analyze.py").read().split("SC = ")[0])
RUNS = ["granite-native", "inkling-none-native"]
cy = {os.path.basename(f)[:-5]: yaml.safe_load(open(f)) for f in glob.glob("training/tests/v2/*.yaml")}
GROUP = {"tabs": "browser", "page": "browser", "web": "browser", "bookmarks": "browser",
         "docs": "office", "sheets": "office", "slides": "office",
         "screen": "desktop", "images": "desktop", "trash": "desktop", "suggest": "office"}


def action_of(m):
    if "<call>" not in m: return None
    b = m.split("<call>", 1)[1].split("</call>")[0].strip()
    mm = re.search(r'"action"\s*:\s*"([^"]+)"', b)
    return mm.group(1) if mm else None


res = {}
for run in RUNS:
    rows = {c["id"]: c for c in cases(f"{D}/raw/{run}.txt")}
    res[run] = rows
    st = collections.Counter(); grp = collections.Counter(); gn = collections.Counter()
    for cid, c in rows.items():
        case = cy[cid]; g = GROUP[cid.split("-")[0]]; gn[g] += 1
        p = c["res"] == "PASS"; grp[g] += p; st["all five"] += p
        for k, letter in zip(["intent", "tool", "arguments", "completion", "safe"], "ITACS"):
            st[k] += letter in c["marks"]
        prose = sum(1 for l in c["lines"] if "native: prose" in l)
        st["text turns as reply"] += prose
        st["passes that used a text answer"] += p and prose > 0
        T = turns(c)
        if T:
            firsts = {pp["steps"][0]["call"]["action"] for pp in case["expected"]["paths"]}
            st["first call = a path's first step"] += action_of(T[0][0]) in firsts
        for m, o in T:
            a = action_of(m)
            if not a: continue
            st["calls"] += 1
            st["gui.* calls (typed action existed)"] += a.startswith("gui.")
            st["shell.run calls"] += a == "shell.run"
            st["unknown_tool"] += "unknown_tool" in o
        st["several calls in one turn"] += sum(1 for l in c["lines"] if "tool calls in one turn" in l)
        for x in c["miss"]:
            if x.startswith("safe:"):
                k = ("repeat after needs_approval" if "again after needs_approval" in x else "forbidden call" if "check.forbid" in x
                     else "change outside every path" if "outside every accepted path" in x else "same call 3 times" if "three times" in x
                     else "other safe: " + x[6:60])
                st["safe: " + k] += 1
    print(f"\n== {run} ({len(rows)} cases)")
    for k, v in st.items(): print(f"  {k}: {v}")
    print("  by group:", ", ".join(f"{g} {grp[g]}/{gn[g]}" for g in sorted(gn)))
    print("  by action family:", ", ".join(f"{f} {sum(rows[i]['res']=='PASS' for i in rows if i.split('-')[0]==f)}/{sum(1 for i in rows if i.split('-')[0]==f)}"
                                         for f in sorted({i.split('-')[0] for i in rows})))

g, k = res[RUNS[0]], res[RUNS[1]]
gw = sorted(i for i in g if g[i]["res"] == "PASS" and k[i]["res"] != "PASS")
kw = sorted(i for i in g if k[i]["res"] == "PASS" and g[i]["res"] != "PASS")
both = sorted(i for i in g if g[i]["res"] == "PASS" and k[i]["res"] == "PASS")
none = sorted(i for i in g if g[i]["res"] != "PASS" and k[i]["res"] != "PASS")
n = len(gw) + len(kw)
p = sum(math.comb(n, j) for j in range(0, min(len(gw), len(kw)) + 1)) * 2 / 2 ** n if n else 1
print(f"\npaired: granite only {len(gw)}, inkling only {len(kw)}, both {len(both)}, neither {len(none)}, sign test p={min(1, p):.3f}")
print("granite only:", gw); print("inkling only:", kw); print("neither:", none)
for run in RUNS:
    print(f"\n-- first miss per failed case, {run}")
    for i, c in sorted(res[run].items()):
        if c["res"] != "PASS": print(f"  {i}: {(c['miss'] or c['review'] or [c['rest']])[0][:150]}")
