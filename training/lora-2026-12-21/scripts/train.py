"""LoRA on attention (rank 16) + routed experts (rank 2 per expert) on the Inkling-2-Mini Q4_K_M GGUF. Assistant-only loss.
usage: train.py --alpha 16 [--data F] [--out DIR] [--steps N] [--export] [--check]
One sample per model turn: earlier thoughts are dropped (the harness drops them), only the last turn and its thought get loss.
--alpha is used for attention and experts alike (Thinking Machines: fixed alpha over ranks), so rank-2 experts get scaling alpha / 2."""
import argparse, json, random, time, os, torch
from unsloth import FastModel
from peft import get_peft_model_state_dict, set_peft_model_state_dict
ap = argparse.ArgumentParser()
ap.add_argument("--steps", type=int, default=0); ap.add_argument("--epochs", type=int, default=1)
ap.add_argument("--out", default="/workspace/work/lora2/out"); ap.add_argument("--lr", type=float, default=1e-4)
ap.add_argument("--r", type=int, default=16); ap.add_argument("--alpha", type=float, required=True)
ap.add_argument("--expert-r", type=int, default=2); ap.add_argument("--max-len", type=int, default=5120)
ap.add_argument("--offload", type=int, default=0); ap.add_argument("--optim8bit", action="store_true")
ap.add_argument("--data", default="/workspace/work/data/kept-all.jsonl"); ap.add_argument("--check", action="store_true"); ap.add_argument("--val-n", type=int, default=100)
ap.add_argument("--accum", type=int, default=16)
ap.add_argument("--export", action="store_true")
a = ap.parse_args()
off = {"offload_layers": a.offload} if a.offload else {}
model, tok = FastModel.from_pretrained(model_name="/workspace/work/gguf", gguf_file="Inkling-2-Mini-UD-Q4_K_M.gguf",
                                       gguf_packed=True, max_seq_length=a.max_len, load_in_4bit=False, **off)
EXPERTS = ["mlp.experts.gate_up_proj", "mlp.experts.down_proj"]
keys = [r"mlp\.experts(?:\.gate_up_proj)?", r"mlp\.experts(?:\.down_proj)?"]  # key format of cap_expert_lora_rank
ealpha = a.alpha
model = FastModel.get_peft_model(model, r=a.r, lora_alpha=a.alpha, lora_dropout=0.0, bias="none", random_state=3407,
    target_modules=r".*self_attn\.(q_proj|k_proj|v_proj)\.linear|.*self_attn\.o_proj\.(linear|gate_proj)",
    target_parameters=EXPERTS, rank_pattern={k: a.expert_r for k in keys}, alpha_pattern={k: ealpha for k in keys},
    use_gradient_checkpointing="unsloth", **off)
model.print_trainable_parameters()
# Stop if the experts are missing or a scaling is not alpha / rank of its part.
seen = {}
for name, m in model.named_modules():
    if "default" not in getattr(m, "lora_A", {}): continue
    kind = "expert" if "experts" in name else "attention"
    A = m.lora_A["default"]; A = getattr(A, "weight", A)
    seen.setdefault(kind, []).append((name, m.r["default"], m.scaling["default"], tuple(A.shape)))
for kind, v in seen.items(): print(kind, "modules", len(v), "first", v[0], flush=True)
assert set(seen) == {"attention", "expert"}, seen.keys()
want = {"attention": a.alpha / a.r, "expert": ealpha / a.expert_r}
assert all(abs(x[2] - want[k]) < 1e-9 for k, v in seen.items() for x in v), ("scaling differs", want)

rows = [json.loads(l) for l in open(a.data)]
for r in rows:
    for m in r["messages"]:
        for tc in m.get("tool_calls") or []:
            if isinstance(tc["function"]["arguments"], str): tc["function"]["arguments"] = json.loads(tc["function"]["arguments"])
areas = sorted({r["area"] for r in rows}); rng = random.Random(42)
val_ids = set()
for ar in areas:
    ids = [r["id"] for r in rows if r["area"] == ar]; rng.shuffle(ids); val_ids |= set(ids[:max(1, round(len(ids) * .05))])
train = [r for r in rows if r["id"] not in val_ids]; val = [r for r in rows if r["id"] in val_ids]
def turns(rs): return [(r, k) for r in rs for k, m in enumerate(r["messages"]) if m["role"] == "assistant"]
train, val = turns(train), turns(val); random.Random(1).shuffle(val); val = val[:a.val_n]  # held-out loss on a fixed sample of turns
print("train samples", len(train), "val samples", len(val), flush=True)

def enc(s):
    r, k = s
    pre = [{x: v for x, v in m.items() if x != "reasoning_content"} for m in r["messages"][:k]]
    kw = dict(tools=r["tools"], reasoning_effort="none", tokenize=True, return_dict=True)
    p = tok.apply_chat_template(pre, **kw)["input_ids"]
    o = tok.apply_chat_template(pre + [r["messages"][k]], return_assistant_tokens_mask=True, **kw)
    ids, mk = o["input_ids"], [m if i >= len(p) else 0 for i, m in enumerate(o["assistant_masks"])]
    assert ids[:len(p)] == p and len(ids) <= a.max_len and sum(mk) > 0, (r["id"], k, len(ids), sum(mk))
    return torch.tensor([ids]), torch.tensor([[x if m else -100 for x, m in zip(ids, mk)]])
if a.check:  # encode every sample: prefix equal, loss on the last turn only, length
    L = [(enc(x)[0].shape[1], sum(enc(x)[1][0] != -100)) for x in train + val]
    print("CHECK ok", len(L), "max len", max(l for l, _ in L), "loss tokens min/max", min(t for _, t in L), max(t for _, t in L), flush=True); raise SystemExit
if a.optim8bit:
    import bitsandbytes as bnb; AdamW = bnb.optim.AdamW8bit
else: AdamW = torch.optim.AdamW
opt = AdamW([p for p in model.parameters() if p.requires_grad], lr=a.lr, weight_decay=0.0)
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
    order = random.Random(ep).sample(train, len(train))
    for i in range(0, len(order) - a.accum + 1, a.accum):
        if ep * per_ep + i // a.accum < step: continue  # done before the resume
        ls = []
        for r in order[i:i + a.accum]:
            l, n = loss_of(r); (l / a.accum).backward(); ls.append(l.item()); toks += n
        torch.nn.utils.clip_grad_norm_(model.parameters(), 1.0); opt.step(); sched.step(); opt.zero_grad(set_to_none=True); step += 1
        el = time.time() - t0
        print(f"step {step}/{total} loss {sum(ls)/len(ls):.4f} tok/s {toks/el:.0f} elapsed {el/60:.1f}m peak {torch.cuda.max_memory_allocated()/2**30:.1f}GiB", flush=True)
        if step % max(1, total // 10) == 0:  # also in --steps tests, so the save and resume path is tested
            model.save_pretrained(f"{a.out}/ckpt-{step}")
            torch.save({"lora": get_peft_model_state_dict(model), "opt": opt.state_dict(), "sched": sched.state_dict(), "step": step}, state + ".tmp")
            os.replace(state + ".tmp", state)
            print(f"step {step} val loss {evaluate():.4f}", flush=True)
        if a.steps and step >= a.steps: break
        if step >= total: break
    if a.steps and step >= a.steps: break
print("val loss", evaluate(), flush=True)
model.save_pretrained(f"{a.out}/adapter")
if a.export: model.save_pretrained_gguf(f"{a.out}/gguf", tok, save_method="lora")
print("DONE", flush=True)
