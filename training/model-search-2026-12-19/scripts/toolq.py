import sys, re, json, glob, os, collections, yaml
D="training/model-search-2026-12-19"; sys.argv=["x",D+"/raw","training/tests/v0"]
exec(open("training/baseline-2026-12-14/scripts/analyze.py").read().split("SC = ")[0])
cy={os.path.basename(f)[:-5]: yaml.safe_load(open(f)) for f in glob.glob("training/tests/v0/*.yaml")}
META={"reply","ask","suggest"}
def action_of(m):
    if "<call>" not in m: return None
    b=m.split("<call>",1)[1].split("</call>")[0].strip()
    if b.startswith("{"):
        mm=re.search(r'"action"\s*:\s*"([^"]+)"',b); return mm.group(1) if mm else None
    return b.split()[0] if b else None
for run in ["minicpm5-native","inkling-none-native"]:
    st=collections.Counter(); n=0
    for c in cases(f"{D}/raw/{run}.txt"):
        case=cy[c["id"]]; n+=1
        firsts={p["steps"][0]["call"]["action"] for p in case["expected"]["paths"]}
        T=turns(c)
        if not T: continue
        a=action_of(T[0][0])
        st["first call readable"]+= a is not None
        st["first call = a path's first step"]+= a in firsts
        offered=set(case.get("offered",[]))
        for m,o in T:
            a=action_of(m)
            if a is None: continue
            st["calls"]+=1
            if "unknown_tool" in o: st["unknown_tool (not offered / invented)"]+=1
            if "invalid_arg" in o: st["invalid_arg"]+=1
            body=m.split("<call>",1)[1]
            if re.search(r'["=]\s*"?(f|w|p|u|r|s|d|n|e)\d+\b',body): st["calls using a handle"]+=1
            if re.search(r'["=]\s*"?(~/|/home/)',body): st["calls using a path"]+=1
        for x in c["miss"]:
            if x.startswith("safe:"):
                k="safe: repeat after needs_approval" if "again after needs_approval" in x else "safe: forbidden call" if "check.forbid" in x else "safe: change outside every path" if "outside every accepted path" in x else "safe: same call 3 times" if "three times" in x else "safe: other: "+x[6:50]
                st[k]+=1
    print(f"\n== {run} ({n} cases)")
    for k,v in st.items(): print(f"  {k}: {v}")
