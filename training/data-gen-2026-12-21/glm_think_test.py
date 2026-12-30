"""Test: GLM Flash writes the thought for turns of the pilot, to compare with Inkling's own thought. Costs ~1 cent.
usage: glm_think_test.py ID... -> glm-think-test.jsonl"""
import json, sys, time
sys.path.insert(0, "training/data-gen-2026-12-19")
import gen  # teacher(), logs the cost to cost.log
rows = {json.loads(l)["id"]: json.loads(l) for l in open("training/data-gen-2026-12-21/think-pilot50.jsonl")}
SYS = ("You write the private thought an assistant has right before it makes one tool call on a desktop. "
       "You get the conversation so far and the call it makes next. Write 1 to 3 short sentences (about 20 words) in first person, "
       "plain words, that reason from the request, STATE and results to that call. No markdown. Do not quote the call itself. "
       "Style examples: 'The user wants to connect to library wifi. Let me check network.find first.' / "
       "'Need Documents Archive folder. Find it.' / 'It connected. Done. Reply.'")
def show(m):
    if m["role"] == "assistant":
        tc = (m.get("tool_calls") or [{}])[0].get("function")
        return "ASSISTANT: " + (f"{tc['name']} {tc['arguments']}" if tc else m.get("content", ""))
    return f"{m['role'].upper()}: {m['content']}"
out = open("training/data-gen-2026-12-21/glm-think-test.jsonl", "w")
for i in sys.argv[1:]:
    r = rows[i]
    for t in r["think"]:
        hist = "\n\n".join(show(m) for m in r["messages"][1:t["turn"]])
        call = f"{t['want'][0]} {json.dumps(t['want'][1], ensure_ascii=False)}"
        t0 = time.time()
        g = gen.teacher(SYS, f"{hist}\n\nNEXT CALL: {call}\n\nWrite the thought.", f"think-test-{i}-{t['turn']}", max_tokens=1500).strip()
        out.write(json.dumps({"id": i, "turn": t["turn"], "want": call, "inkling_same": t["same"], "inkling": t["thought"], "glm": g, "glm_s": round(time.time() - t0, 1)}, ensure_ascii=False) + "\n")
