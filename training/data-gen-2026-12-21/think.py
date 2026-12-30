"""Add the base model's own thought to each assistant turn. Sends the messages before the turn to llama-server
(base model, no adapter, reasoning_effort none) and keeps the thought only if the model makes the same call.
Usage: think.py IN.jsonl OUT.jsonl [--sample N]   (appends to OUT; a re-run skips finished ids)"""
import json, random, sys, time, urllib.request

URL = "http://127.0.0.1:8080/v1/chat/completions"
META = {"ask", "reply", "suggest"}  # their text differs by nature: the action name must match


def call_of(msg):
    tc = (msg.get("tool_calls") or [None])[0]
    if not tc:  # prose counts as reply, as in the harness
        return ("reply", {}) if (msg.get("content") or "").strip() else (None, {})
    a = tc["function"]["arguments"]
    return tc["function"]["name"], json.loads(a) if isinstance(a, str) else a


def ask(messages, tools):
    body = json.dumps({"messages": messages, "tools": tools, "parallel_tool_calls": False, "temperature": 0, "seed": 1,
                       "max_tokens": 512, "cache_prompt": True}).encode()
    r = json.load(urllib.request.urlopen(urllib.request.Request(URL, body, {"Content-Type": "application/json"}), timeout=600))
    return r["choices"][0]["message"]


def main(src, out, sample=0):
    rows = [json.loads(x) for x in open(src)]
    if sample:  # spread over areas, fixed seed
        rng, by = random.Random(7), {}
        for r in rows:
            by.setdefault(r["area"], []).append(r)
        for v in by.values():
            rng.shuffle(v)
        rows = [r for i in range(sample) for v in by.values() for r in v[i:i + 1]][:sample]
    try:
        done = {json.loads(x)["id"] for x in open(out)}
    except FileNotFoundError:
        done = set()
    t0, turns = time.time(), 0
    with open(out, "a") as f:
        for r in rows:
            if r["id"] in done:
                continue
            info = []
            for i, m in enumerate(r["messages"]):
                if m["role"] != "assistant":
                    continue
                got = ask(r["messages"][:i], r["tools"])
                (wa, wargs), (ga, gargs) = call_of(m), call_of(got)
                same = wa == ga and (wa in META or wargs == gargs)
                thought = (got.get("reasoning_content") or "").strip()
                if same and thought:
                    m["reasoning_content"] = thought
                info.append({"turn": i, "want": [wa, wargs], "got": [ga, gargs], "same": same, "same_name": wa == ga,
                             "thought": thought, "raw": got})
                turns += 1
            f.write(json.dumps({**r, "think": info}, ensure_ascii=False) + "\n")
            f.flush()
    print(f"turns {turns} in {time.time() - t0:.0f}s")


if __name__ == "__main__":
    a = sys.argv[1:]
    main(a[0], a[1], int(a[a.index("--sample") + 1]) if "--sample" in a else 0)
