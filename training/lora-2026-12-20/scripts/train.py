"""Attention-only LoRA on the Inkling-2-Mini Q4_K_M GGUF (Unsloth packed load). Custom loop, assistant-only loss.
usage: train.py --steps N (0 = full run) --epochs 2 --out DIR [--export]"""
import argparse, json, random, time, os, torch
from unsloth import FastModel
from peft import get_peft_model_state_dict, set_peft_model_state_dict
ap = argparse.ArgumentParser()
ap.add_argument("--steps", type=int, default=0); ap.add_argument("--epochs", type=int, default=2)
ap.add_argument("--out", default="/workspace/work/out"); ap.add_argument("--lr", type=float, default=1e-4)
ap.add_argument("--r", type=int, default=16); ap.add_argument("--alpha", type=int, default=32)
ap.add_argument("--accum", type=int, default=16); ap.add_argument("--longest", action="store_true")
ap.add_argument("--export", action="store_true")
a = ap.parse_args()
model, tok = FastModel.from_pretrained(model_name="/workspace/work/gguf", gguf_file="Inkling-2-Mini-UD-Q4_K_M.gguf",
                                       gguf_packed=True, max_seq_length=4096, load_in_4bit=False)
model = FastModel.get_peft_model(model, r=a.r, lora_alpha=a.alpha, lora_dropout=0.0, bias="none", random_state=3407,
    target_modules=r".*self_attn\.(q_proj|k_proj|v_proj)\.linear|.*self_attn\.o_proj\.(linear|gate_proj)",
    use_gradient_checkpointing="unsloth")
model.print_trainable_parameters()

rows = [json.loads(l) for l in open("/workspace/work/data/kept-all.jsonl")]
for r in rows:
    for m in r["messages"]:
        for tc in m.get("tool_calls") or []:
            if isinstance(tc["function"]["arguments"], str): tc["function"]["arguments"] = json.loads(tc["function"]["arguments"])
areas = sorted({r["area"] for r in rows}); rng = random.Random(42)
val_ids = set()
for ar in areas:
    ids = [r["id"] for r in rows if r["area"] == ar]; rng.shuffle(ids); val_ids |= set(ids[:max(1, round(len(ids) * .05))])
train = [r for r in rows if r["id"] not in val_ids]; val = [r for r in rows if r["id"] in val_ids]
print("train", len(train), "val", len(val), flush=True)

def enc(r):
    o = tok.apply_chat_template(r["messages"], tools=r["tools"], reasoning_effort="none", tokenize=True, return_dict=True,
                                return_assistant_tokens_mask=True)
    ids, mk = o["input_ids"], o["assistant_masks"]
    assert len(ids) <= 4096 and sum(mk) > 0, (r["id"], len(ids), sum(mk))
    return torch.tensor([ids]), torch.tensor([[x if m else -100 for x, m in zip(ids, mk)]])
if a.longest:  # memory check: longest example first
    train.sort(key=lambda r: -len(json.dumps(r))); 
opt = torch.optim.AdamW([p for p in model.parameters() if p.requires_grad], lr=a.lr, weight_decay=0.0)
total = a.steps or (len(train) // a.accum) * a.epochs
sched = torch.optim.lr_scheduler.LambdaLR(opt, lambda s: min(1, (s + 1) / 5) * max(0.0, 1 - s / total) if total > 5 else 1)
def loss_of(r):
    x, y = enc(r); out = model(input_ids=x.cuda(), labels=y.cuda()); return out.loss, x.shape[1]
def evaluate():
    model.eval(); tot = 0
    with torch.no_grad():
        for r in val: tot += loss_of(r)[0].item()
    model.train(); return tot / len(val)
os.makedirs(a.out, exist_ok=True)
step = 0; state = f"{a.out}/resume.pt"
if os.path.exists(state):  # resume: adapter weights, optimizer, schedule
    s = torch.load(state, map_location="cpu")
    set_peft_model_state_dict(model, s["lora"]); opt.load_state_dict(s["opt"]); sched.load_state_dict(s["sched"]); step = s["step"]
    print("resumed at step", step, flush=True)
else:
    print("base val loss", evaluate(), flush=True)
model.train(); t0 = time.time(); toks = 0; per_ep = len(train) // a.accum
for ep in range(a.epochs):
    order = train[:] if a.longest else random.Random(ep).sample(train, len(train))
    for i in range(0, len(order) - a.accum + 1, a.accum):
        if ep * per_ep + i // a.accum < step: continue  # done before the resume
        ls = []
        for r in order[i:i + a.accum]:
            l, n = loss_of(r); (l / a.accum).backward(); ls.append(l.item()); toks += n
        torch.nn.utils.clip_grad_norm_(model.parameters(), 1.0); opt.step(); sched.step(); opt.zero_grad(set_to_none=True); step += 1
        el = time.time() - t0
        print(f"step {step}/{total} loss {sum(ls)/len(ls):.4f} tok/s {toks/el:.0f} elapsed {el/60:.1f}m peak {torch.cuda.max_memory_allocated()/2**30:.1f}GiB", flush=True)
        if step % max(1, total // 10) == 0 and not a.steps:
            model.save_pretrained(f"{a.out}/ckpt-{step}")
            torch.save({"lora": get_peft_model_state_dict(model), "opt": opt.state_dict(), "sched": sched.state_dict(), "step": step}, state + ".tmp")
            os.replace(state + ".tmp", state)
        if a.steps and step >= a.steps: break
        if step >= total: break
    if a.steps and step >= a.steps: break
print("val loss", evaluate(), flush=True)
model.save_pretrained(f"{a.out}/adapter")
if a.export: model.save_pretrained_gguf(f"{a.out}/gguf", tok, save_method="lora")
print("DONE", flush=True)
