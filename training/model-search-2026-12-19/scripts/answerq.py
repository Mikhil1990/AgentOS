import sys, re, json, collections
D="training/model-search-2026-12-19"; sys.argv=["x",D+"/raw","training/tests/v0"]
exec(open("training/baseline-2026-12-14/scripts/analyze.py").read().split("SC = ")[0])
TOK=re.compile(r"(~/[\w./-]+|/home/[\w./-]+|\b[fwpurdsne]\d+\b|\b\d+(?:[.:]\d+)+\b|\b\d{2,}\b)")
def reply_text(m):
    if "<call>" not in m: return None
    b=m.split("<call>",1)[1].split("</call>")[0]
    if '"action":"reply"' not in b.replace(" ","") and not b.strip().startswith("reply"): return None
    mm=re.search(r'"text"\s*:\s*"((?:[^"\\]|\\.)*)"',b) or re.search(r'text="((?:[^"\\]|\\.)*)"',b)
    return mm.group(1) if mm else None
out={}
for run in ["minicpm5-native","inkling-none-native"]:
    st=collections.Counter(); ex=[]; per={}
    for c in cases(f"{D}/raw/{run}.txt"):
        seen="\n".join(c["lines"])
        T=turns(c); finals=[reply_text(m) for m,_ in T]; finals=[f for f in finals if f]
        if not finals: continue
        f=finals[-1]; st["cases with a final reply"]+=1; st["words"]+=len(f.split())
        # facts in reply not shown before (strip the reply itself from seen)
        shown=seen.replace(f,"")
        bad=[t for t in TOK.findall(f) if t.rstrip(".") not in shown]
        if bad: st["replies with a fact not shown to the model"]+=1; ex.append((c["id"],bad[:4],f[:160]))
        st["passed"]+= c["res"]=="PASS"
        per[c["id"]]=(c["res"],f,bad)
    out[run]=per
    print(f"\n== {run}: {dict(st)}  mean words {st['words']/max(1,st['cases with a final reply']):.0f}")
    for e in ex[:8]: print("   ",e)

