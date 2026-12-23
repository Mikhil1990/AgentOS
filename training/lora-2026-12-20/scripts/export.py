"""Convert a saved PEFT adapter to the llama.cpp LoRA GGUF. Usage: export.py <adapter dir> <out dir>"""
import sys, torch
from safetensors.torch import load_file
from unsloth import FastModel
from peft import set_peft_model_state_dict
model, tok = FastModel.from_pretrained(model_name="/workspace/work/gguf", gguf_file="Inkling-2-Mini-UD-Q4_K_M.gguf",
                                       gguf_packed=True, max_seq_length=4096, load_in_4bit=False)
model = FastModel.get_peft_model(model, r=16, lora_alpha=32, lora_dropout=0.0, bias="none",
    target_modules=r".*self_attn\.(q_proj|k_proj|v_proj)\.linear|.*self_attn\.o_proj\.(linear|gate_proj)")
r = set_peft_model_state_dict(model, load_file(sys.argv[1] + "/adapter_model.safetensors"))
assert not r.unexpected_keys, r.unexpected_keys[:5]
model.save_pretrained_gguf(sys.argv[2], tok, save_method="lora")
