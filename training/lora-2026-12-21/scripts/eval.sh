#!/bin/bash
# Native run (D54) of the second adapter, thinking recorded: the 25 cases (broken, fixed), then v2, v1, v0 in full.
# Same llama-server flags as the base runs. A re-run skips finished cases. Run on the laptop.
REPO=$(cd "$(dirname "$0")/../../.." && pwd); D=$REPO/training/lora-2026-12-21; OLD=$REPO/training/lora-2026-12-20; OUT=$D/eval
L=$HOME/llama.cpp/llama-b13171; C=$HOME/llama.cpp/cudart-llama-b13171-bin-ubuntu-cuda-12.8-x64
mkdir -p $OUT/think; cd $REPO
LD_LIBRARY_PATH=$L:$C $L/llama-server -m $HOME/models/inkling-2-mini/Inkling-2-Mini-UD-Q4_K_M.gguf --jinja -ngl 99 --n-cpu-moe 99 \
  -c 16384 --host 127.0.0.1 --port 8080 --chat-template-kwargs '{"reasoning_effort":"none"}' \
  --lora $D/out/gguf/gguf-lora-f16.gguf > $OUT/server.log 2>&1 &
SP=$!
for i in $(seq 1 120); do curl -s 127.0.0.1:8080/health | grep -q ok && break; sleep 2; done
curl -s 127.0.0.1:8080/lora-adapters > $OUT/adapter-scale.json
python3 training/lora-2026-12-21/scripts/record.py $OUT/think & PP=$!
sleep 1
for set in broken fixed v2 v1 v0; do
  case $set in broken|fixed) cases=$(cat $OLD/$set.txt) ;; *) cases=$(ls training/tests/$set/*.yaml) ;; esac
  for p in $cases; do
    id=$(basename $p .yaml); s=$(basename $(dirname $p))
    grep -qsE "^(PASS|FAIL) $id " $OUT/$set.txt && continue
    echo "$s-$id" > $OUT/think/current; rm -f $OUT/think/$s-$id.jsonl
    ./target/debug/agentos-eval run --format b --model native:http://127.0.0.1:8081 --show $p >> $OUT/$set.txt 2>&1
    echo "$(date +%H:%M) $set $id: $(grep -oE "^(PASS|FAIL) $id " $OUT/$set.txt | tail -1)" >> $OUT/progress.log
  done
done
echo DONE >> $OUT/progress.log
kill $PP $SP; wait 2>/dev/null
