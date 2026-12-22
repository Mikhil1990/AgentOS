"""Numbers from a think.py output: match rate, empty thoughts, thought length, by area and action. usage: think_stats.py FILE"""
import json, sys, collections, statistics
rows = [json.loads(x) for x in open(sys.argv[1])]
t = [(r, i) for r in rows for i in r["think"]]
n = len(t); same = [x for x in t if x[1]["same"]]; name = [x for x in t if x[1]["same_name"]]
th = [x for x in t if x[1]["thought"]]; keep = [x for x in same if x[1]["thought"]]
print(f"examples {len(rows)}, model turns {n}")
print(f"same call {len(same)} ({len(same)/n:.0%}); same action name {len(name)} ({len(name)/n:.0%}); thought present {len(th)} ({len(th)/n:.0%}); kept (same call + thought) {len(keep)} ({len(keep)/n:.0%})")
L = [len(x[1]["thought"].split()) for x in th]
print(f"thought words: median {statistics.median(L)}, p90 {sorted(L)[int(len(L)*.9)]}, max {max(L)}")
by = collections.defaultdict(lambda: [0, 0])
for r, i in t:
    by[r["area"]][0] += 1; by[r["area"]][1] += i["same"]
print("same call by area:", {a: f"{b}/{a_}" for a, (a_, b) in by.items()})
miss = collections.Counter((i["want"][0], i["got"][0]) for r, i in t if not i["same_name"])
print("different action (wanted -> got):", miss.most_common(8))
first = [x for x in t if x[1]["turn"] == min(j["turn"] for j in x[0]["think"])]
print(f"first turns with thought: {sum(bool(x[1]['thought']) for x in first)} of {len(first)}")
