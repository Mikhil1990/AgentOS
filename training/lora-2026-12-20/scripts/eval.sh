#!/bin/bash
# Native run (D54) of v0, v1, v2 with the LoRA, same llama-server flags as the base runs. Run on the laptop.
REPO=$(cd "$(dirname "$0")/../../.." && pwd); D=$REPO/training/lora-2026-12-20; OUT=$D/raw
L=$HOME/llama.cpp/llama-b13171; C=$HOME/llama.cpp/cudart-llama-b13171-bin-ubuntu-cuda-12.8-x64
cd $REPO
LD_LIBRARY_PATH=$L:$C $L/llama-server -m $HOME/models/inkling-2-mini/Inkling-2-Mini-UD-Q4_K_M.gguf --jinja -ngl 99 --n-cpu-moe 99 \
  -c 16384 --host 127.0.0.1 --port 8080 --chat-template-kwargs '{"reasoning_effort":"none"}' --lora $D/out/gguf/gguf-lora-f16.gguf > $OUT/server.log 2>&1 &
SP=$!
for i in $(seq 1 120); do curl -s 127.0.0.1:8080/health | grep -q ok && break; sleep 2; done
# Base results per suite; a later file overrides an earlier one (v2 had 3 cases re-run).
declare -A BASE=( [v2]="training/apps-native-2026-12-19/raw/inkling-none-native.txt training/apps-native-2026-12-19/raw/inkling-none-fix3-native.txt"
  [v1]=training/v1-native-2026-12-19/raw/inkling-none-native.txt [v0]=training/model-search-2026-12-19/raw/inkling-none-native.txt )
# All cases the base failed run first. Then the smallest set of base-passed cases that covers every action
# (pick_pass.py), to see that the adapter still uses the whole vocabulary. A re-run skips finished cases.
run() {  # <output name> <case paths...>
  local name=$1 todo= n=0; shift
  for p in "$@"; do id=$(basename $p .yaml); s=$(basename $(dirname $p))
    grep -qsE "^(PASS|FAIL) $id " $OUT/${name%%-*}-$s*.txt || { todo="$todo $p"; n=$((n+1)); }; done
  [ $n = 0 ] && return
  echo "$(date +%H:%M) start $name ($n cases)" >> $OUT/progress.log
  ./target/debug/agentos-eval run --format b --model native:http://127.0.0.1:8080 --show $todo > $OUT/$name.txt 2>&1
  echo "$(date +%H:%M) done $name: $(tail -1 $OUT/$name.txt)" >> $OUT/progress.log
}
for s in v2 v1 v0; do
  ids=$(awk '/^(PASS|FAIL) /{r[$2]=$1} END{for(i in r) if(r[i]=="FAIL") print i}' ${BASE[$s]} | sort)
  name=FAIL-$s; [ -s $OUT/$name.txt ] && name=FAIL-$s-rest
  run $name $(for i in $ids; do echo training/tests/$s/$i.yaml; done)
done
for s in v2 v1 v0; do name=PASS-$s; [ -s $OUT/$name.txt ] && name=PASS-$s-rest; run $name $(grep /tests/$s/ $D/pass-subset.txt); done
kill $SP; wait $SP 2>/dev/null
