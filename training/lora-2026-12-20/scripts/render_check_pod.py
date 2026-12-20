import json, hashlib, random
from unsloth import FastModel
_, tok = FastModel.from_pretrained(model_name="/workspace/work/gguf", gguf_file="Inkling-2-Mini-UD-Q4_K_M.gguf", gguf_packed=True, max_seq_length=4096, load_in_4bit=False)  # the tokenizer train.py uses
want = json.load(open("/workspace/work/data/render_hashes.json")); bad = []; shown = False
for l in open("/workspace/work/data/kept-all.jsonl"):
    r = json.loads(l)
    for m in r["messages"]:
        for tc in m.get("tool_calls") or []: tc["function"]["arguments"] = json.loads(tc["function"]["arguments"])
    kw = dict(tools=r["tools"], reasoning_effort="none")
    if hashlib.sha256(tok.apply_chat_template(r["messages"], tokenize=False, **kw).encode()).hexdigest() != want[r["id"]]: bad.append(r["id"])
    elif not shown:
        shown = True
        o = tok.apply_chat_template(r["messages"], tokenize=True, return_dict=True, return_assistant_tokens_mask=True, **kw)
        print("LOSS TEXT:", repr(tok.decode([i for i, m in zip(o["input_ids"], o["assistant_masks"]) if m]))[:900])
print("checked", len(want), "mismatches", len(bad), bad[:5])
