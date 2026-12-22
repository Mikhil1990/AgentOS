#!/bin/bash
# Every 30 min: one line in progress.log (time, jobs, export container steps since start, thinking turns done, GPU, pods). Stop with: kill <pid>
cd "$(dirname "$0")/../.."; D=training/data-gen-2026-12-21; S=$(date -u +%Y-%m-%dT%H:%M:%S)
while true; do
  ex=$(docker events --since "$S" --until 0s --filter event=exec_create 2>/dev/null | grep -o 'bash -s [0-9a-f]*' | sort -u | wc -l)
  th=$(cat $D/think-*.jsonl 2>/dev/null | wc -l)
  echo "$(date '+%F %H:%M') jobs: $(pgrep -f 'finalize|think.py' | wc -l) | container ids since start: $ex | thinking examples done: $th | gpu: $(nvidia-smi --query-gpu=memory.used,utilization.gpu --format=csv,noheader | tr -d ' ') | pods: $(RUNPOD_NO_UPDATE_CHECK=1 runpodctl pod list 2>&1 | tr -d ' \n')" >> $D/progress.log
  sleep 1800
done
