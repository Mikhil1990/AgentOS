"""Compare a LoRA GGUF with its PEFT adapter: expert tensors present, and llama.cpp strength (alpha / rank) equals PEFT's.
usage: check_export.py <dir with gguf-lora-f16.gguf + adapter_model.safetensors> <gguf-py dir>"""
import sys, json, struct, numpy as np
D = sys.argv[1]; sys.path.insert(0, sys.argv[2])
from gguf import GGUFReader
g = GGUFReader(f"{D}/gguf-lora-f16.gguf"); T = {t.name: t for t in g.tensors}
alpha = float(g.fields["adapter.lora.alpha"].parts[-1][0])
print("tensors", len(T), "alpha", alpha, "expert tensors", sum("_exps" in n for n in T))
for n in sorted(T):
    if n.startswith("blk.0."): print(" ", n, list(T[n].data.shape))
f = open(f"{D}/adapter_model.safetensors", "rb"); n = struct.unpack("<Q", f.read(8))[0]; H = json.loads(f.read(n))
def st(key):
    a, b = H[key]["data_offsets"]; f.seek(8 + n + a); raw = f.read(b - a); shape = H[key]["shape"]
    if H[key]["dtype"] == "BF16": x = (np.frombuffer(raw, np.uint16).astype(np.uint32) << 16).view(np.float32)
    else: x = np.frombuffer(raw, np.float32)
    return x.reshape(shape).astype(np.float32)
for k in H:
    if "layers.0." in k: print(" peft", k.split("layers.0.")[1], H[k]["shape"], H[k]["dtype"])
def arr(name): return np.asarray(T[name].data, np.float32)
# llama.cpp applies b @ a * alpha / r, r = rows of a (per expert for experts). Compare norms with PEFT b @ a * 1.0.
for k in [k for k in H if k.endswith("lora_A.weight") and "layers.0." in k]:
    A, B = st(k), st(k.replace("lora_A", "lora_B")); print(" norm peft", k.split("layers.0.")[1][:-14], round(float(np.linalg.norm(B @ A if B.ndim == 2 and B.shape[1] == A.shape[0] else A)), 6), A.shape, B.shape)
cfg = json.load(open(f"{D}/adapter_config.json")); layout = cfg.get("unsloth_fused_expert_lora", {})
# PEFT scaling per part: attention lora_alpha / r, experts alpha_pattern / rank_pattern.
asc = cfg["lora_alpha"] / cfg["r"]; esc = list(cfg["alpha_pattern"].values())[0] / list(cfg["rank_pattern"].values())[0]
print("peft scaling attention", asc, "experts", esc)
print("expert layout", layout)
worst = {}
for layer in range(24):
    P = f"base_model.model.model.layers.{layer}.mlp.experts."
    for leaf, pre, rows in (("ffn_gate_up", P + "base_layer.", slice(None)), ("ffn_down", P, slice(None))):
        A, B = st(pre + "lora_A.weight"), st(pre + "lora_B.weight")
        a = arr(f"blk.{layer}.{leaf}_exps.weight.lora_a").reshape(128, 2, -1); b = arr(f"blk.{layer}.{leaf}_exps.weight.lora_b").reshape(128, -1, 2)
        for e in range(0, 128, 17):
            want = B.reshape(B.shape[0], 2, 128)[:, :, e] @ A[2 * e:2 * e + 2] * esc; got = b[e] @ a[e] * alpha / 2
            worst[leaf] = max(worst.get(leaf, 0), float(np.linalg.norm(got - want) / np.linalg.norm(want)))
    for gn, pk in (("attn_q", "q_proj"), ("attn_output", "o_proj")):
        P = f"base_model.model.model.layers.{layer}.self_attn.{pk}.linear."
        want = st(P + "lora_B.weight") @ st(P + "lora_A.weight") * asc
        got = arr(f"blk.{layer}.{gn}.weight.lora_b") @ arr(f"blk.{layer}.{gn}.weight.lora_a") * alpha / 16
        worst[gn] = max(worst.get(gn, 0), float(np.linalg.norm(got - want) / np.linalg.norm(want)))
print("largest relative difference", worst)
# All experts of all layers together (single experts with no tokens have a zero delta).
for leaf, pre in (("ffn_gate_up", "base_layer."), ("ffn_down", "")):
    num = den = f16 = 0.0
    for layer in range(24):
        P = f"base_model.model.model.layers.{layer}.mlp.experts.{pre}"
        A, B = st(P + "lora_A.weight").reshape(128, 2, -1), st(P + "lora_B.weight").reshape(2304, 2, 128).transpose(2, 0, 1)
        a = arr(f"blk.{layer}.{leaf}_exps.weight.lora_a").reshape(128, 2, -1); b = arr(f"blk.{layer}.{leaf}_exps.weight.lora_b").reshape(128, 2304, 2)
        want = B @ A * esc; got = b @ a * (alpha / 2); round16 = (B * esc / (alpha / 2)).astype(np.float16).astype(np.float32) @ a * (alpha / 2)
        num += float(((got - want) ** 2).sum()); f16 += float(((round16 - want) ** 2).sum()); den += float((want ** 2).sum())
    print(leaf, "all experts: relative difference", (num / den) ** .5, "| f16 rounding alone", (f16 / den) ** .5, "| typical |lora_b|", float(np.median(np.abs(b[b != 0]))))
