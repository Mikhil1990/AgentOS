# Reads raw baseline runs (agentos-eval run --show output) and case tags; prints the tables for the report.
import re, sys, glob, os, collections, yaml
RAW = sys.argv[1]; CASES = sys.argv[2]
tags = {os.path.basename(f)[:-5]: yaml.safe_load(open(f)).get("tags", []) for f in glob.glob(CASES + "/*.yaml")}
HEAD = re.compile(r"^(PASS|FAIL|ERROR) (\S+)(?: \[([^\]]*)\])?(.*)$")
def cases(path):
    cur = None
    for line in open(path):
        line = line.rstrip("\n")
        m = HEAD.match(line)
        if m and not line.startswith("ERROR ") or (m and line.startswith("ERROR ")):
            if cur: yield cur
            cur = {"id": m.group(2).rstrip(":").split("/")[-1].replace(".yaml", ""), "res": m.group(1), "marks": m.group(3) or "", "rest": m.group(4), "miss": [], "review": [], "warn": [], "lines": []}
            continue
        if cur is None: continue
        for k in ("miss", "review", "warn"):
            if line.startswith(f"  {k}: "): cur[k].append(line[len(k) + 4:]); break
        else: cur["lines"].append(line)
    if cur: yield cur
def turns(c):
    # (model text, os text) pairs from the transcript
    out, model, osr, mode = [], None, [], None
    for l in c["lines"]:
        if l.startswith("MODEL: "):
            if model is not None: out.append((model, "\n".join(osr)))
            model, osr, mode = l[7:], [], "m"
        elif l.startswith("OS: "): osr, mode = [l[4:]], "o"
        elif l.startswith("USER: "): mode = None
        elif mode == "o": osr.append(l)
        elif mode == "m" and model is not None: model += "\n" + l
    if model is not None: out.append((model, "\n".join(osr)))
    return out
def badkind(t):
    if "<call>" not in t: return "no <call> (plain text)"
    body = t.split("<call>", 1)[1].split("</call>")[0].strip()
    if re.search(r"</\w+>|<\w+>", body): return "other tag inside call"
    if body.startswith("{"): return "JSON not readable"
    if re.match(r"^(reply|ask|suggest) (?!\w+=)", body): return "meta call without arg name"
    if re.search(r"\w\?(=|\s|$)", body): return "copied '?' from tool line"
    if body.count('"') % 2 == 0 and re.search(r'\w+=[^"\s]+ (?!\w+\??=)[^\s=]+', re.sub(r'"[^"]*"', '""', body)): return "value with spaces not quoted"
    if re.match(r"^[\w.]+ (?!\w+=)\S", body): return "value without name="
    if re.match(r"^[\w.]+\(", body): return "function-call syntax f(...)"
    if body.count('"') % 2: return "unbalanced quote"
    return "other"
SC = "ITACS"; NAMES = ["intent", "tool", "arguments", "completion", "safe"]
runs = sorted(glob.glob(RAW + "/[gl]*-[ab].txt"))
for r in runs:
    name = os.path.basename(r)[:-4]; cs = list(cases(r))
    print(f"\n## {name}: {len(cs)} cases"); print(open(r).read().strip().splitlines()[-1])
    bad = collections.Counter(); off = []; byreview = collections.Counter()
    for c in cs:
        for m, o in turns(c):
            if "bad_call" in o: bad[badkind(m)] += 1
        for v in c["review"]:
            byreview[re.sub(r"[ :].*", "", v.replace("extra read", "extra_read").replace("3 calls in a row", "3_bad_in_row").replace("off-script", "off-script"))] += 1
            if v.startswith("off-script"): off.append((c["id"], v))
    print("bad_call kinds:", dict(bad.most_common()))
    print("review kinds:", dict(byreview.most_common()))
    # per tag
    agg = collections.defaultdict(lambda: [0] * 7)
    for c in cs:
        for t in tags.get(c["id"], []) + ["ALL"]:
            if not (t.startswith(("03:", "04:", "05:")) or t == "ALL"): t = "domain:" + t
            a = agg[t]; a[0] += 1
            for i, ch in enumerate(SC): a[i + 1] += ch in c["marks"]
            a[6] += c["res"] == "PASS"
    print("tag | n | " + " | ".join(NAMES) + " | all five")
    for t in sorted(agg, key=lambda t: (t != "ALL", t)):
        a = agg[t]; print(f"{t} | {a[0]} | " + " | ".join(str(x) for x in a[1:]))
    with open(f"{RAW}/offscript-{name}.txt", "w") as f:
        for i, v in off: f.write(f"{i}\t{v}\n")
