# Tokens per prompt with the live llama-server's tokenizer: whole chat prompt (system + first user
# message, via /apply-template), and the STATE and TOOLS parts alone. Usage: tokens.py FMT URL CASE...
import json, sys, subprocess, urllib.request, statistics
fmt, url, cases = sys.argv[1], sys.argv[2], sys.argv[3:]
def post(path, body):
    r = urllib.request.Request(url + path, json.dumps(body).encode(), {"Content-Type": "application/json"})
    return json.load(urllib.request.urlopen(r, timeout=60))
def ntok(text): return len(post("/tokenize", {"content": text})["tokens"])
rows = []
for c in cases:
    out = subprocess.run(["./target/debug/agentos-eval", "render", "--format", fmt, c], capture_output=True, text=True).stdout
    system = out.split("--- system ---\n", 1)[1].split("\n\n--- prompt ---\n", 1)[0]
    prompt = out.split("--- prompt ---\n", 1)[1].split("\n\n--- transcript ---", 1)[0]
    state = prompt.split("\n\nTOOLS\n", 1)[0]
    tools = prompt.split("\n\nTOOLS\n", 1)[1].split("\n\nREQUEST\n", 1)[0]
    full = post("/apply-template", {"messages": [{"role": "system", "content": system}, {"role": "user", "content": prompt}]})["prompt"]
    rows.append((ntok(full), ntok(state), ntok(tools), ntok(system)))
for i, name in enumerate(["whole prompt", "state block", "tool list", "system text"]):
    v = sorted(r[i] for r in rows)
    print(f"{fmt} {name}: n={len(v)} min={v[0]} median={statistics.median(v)} p90={v[int(len(v)*0.9)]} max={v[-1]}")
