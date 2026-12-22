#!/usr/bin/env bash
# Pod setup for the Inkling-2-Mini LoRA. Idempotent. Needs HF_TOKEN in the environment.
# Everything lives on the volume (/workspace, 100 GB free after the gemma cleanup), so only the first pod runs this in full.
set -euo pipefail
W=/workspace/work; mkdir -p $W; cd $W
export HF_HOME=$W/hf UV_CACHE_DIR=/root/uv-cache UV_LINK_MODE=copy
command -v uv >/dev/null || pip install -q uv
[ -x venv/bin/python ] || uv venv venv --python 3.12
uv pip install --python venv/bin/python unsloth==2026.12.13 peft==0.22.0 "gguf>=0.17.0" hf_transfer
# Inkling needs 5.24.0; unsloth metadata caps it at 5.18.0, so upgrade in a second step.
uv pip install --python venv/bin/python "transformers==5.24.0" protobuf sentencepiece mistral_common  # last three: LoRA GGUF export
venv/bin/python -c "import torch,transformers,peft,unsloth;print(torch.__version__,transformers.__version__,peft.__version__)"
F=$W/gguf/Inkling-2-Mini-UD-Q4_K_M.gguf
if [ ! -f $F ]; then
  mkdir -p $W/gguf
  HF_HUB_ENABLE_HF_TRANSFER=1 venv/bin/python -c "
from huggingface_hub import hf_hub_download
hf_hub_download('unsloth/Inkling-2-Mini-GGUF','Inkling-2-Mini-UD-Q4_K_M.gguf',local_dir='$W/gguf')"
fi
sha256sum $F | cut -c1-16   # expect 78fcedcf93c5d1bf
