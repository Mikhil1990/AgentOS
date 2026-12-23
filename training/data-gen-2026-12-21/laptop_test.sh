#!/bin/bash
# Laptop filter: the second adapter runs every new clean example as a case (same server flags as lora-2026-12-21 eval.sh).
# A fail marks an example that teaches something new. A re-run skips finished cases. Output: laptop-test/{results.txt,progress.log}.
REPO=$(cd "$(dirname "$0")/../.." && pwd); D=$REPO/training/data-gen-2026-12-21; OUT=$D/laptop-test
L=$HOME/llama.cpp/llama-b13171; C=$HOME/llama.cpp/cudart-llama-b13171-bin-ubuntu-cuda-12.8-x64
mkdir -p $OUT; cd $REPO
LD_LIBRARY_PATH=$L:$C $L/llama-server -m $HOME/models/inkling-2-mini/Inkling-2-Mini-UD-Q4_K_M.gguf --jinja -ngl 99 --n-cpu-moe 99 \
  -c 16384 --host 127.0.0.1 --port 8080 --chat-template-kwargs '{"reasoning_effort":"none"}' \
  --lora $REPO/training/lora-2026-12-21/out/gguf/gguf-lora-f16.gguf > $OUT/server.log 2>&1 &
SP=$!
for i in $(seq 1 120); do curl -s 127.0.0.1:8080/health | grep -q ok && break; sleep 2; done
for run in new-main gap-main; do
  for id in $(python3 -c "import json,sys;[print(json.loads(l)['id']) for l in open(sys.argv[1])]" $D/$run/think-glm-clean.jsonl); do
    grep -qsE "^(PASS|FAIL) $id " $OUT/results.txt && continue
    ./target/debug/agentos-eval run --format b --model native:http://127.0.0.1:8080 --show $D/$run/cases/$id.yaml >> $OUT/results.txt 2>&1
    echo "$(date +%H:%M) $(grep -oE "^(PASS|FAIL) $id " $OUT/results.txt | tail -1)" >> $OUT/progress.log
  done
done
echo DONE >> $OUT/progress.log
kill $SP; wait 2>/dev/null
