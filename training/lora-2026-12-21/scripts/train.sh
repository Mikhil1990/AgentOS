#!/usr/bin/env bash
# Full run on the pod. Resumes from out/resume.pt. Stops the pod at the end, pass or fail.
#   setsid nohup bash /workspace/work/lora2/train.sh > /workspace/work/lora2/train.log 2>&1 < /dev/null &
cd /workspace/work
export UV_LINK_MODE=copy HF_HOME=/workspace/work/hf PYTORCH_CUDA_ALLOC_CONF=expandable_segments:True
if [ "${AUTOSTOP:-1}" = 1 ]; then
  stop_pod() {
    # The pod id and API key exist only in the environment of the container's first process.
    eval "$(tr '\0' '\n' < /proc/1/environ | grep -E '^RUNPOD_(POD_ID|API_KEY)=' | sed 's/^/export /')"
    runpodctl pod stop "$RUNPOD_POD_ID" || runpodctl stop pod "$RUNPOD_POD_ID"
  }
  ( sleep 45000; echo "watchdog stop $(date -u)"; stop_pod ) &  # 12.5 h, in case the stop below never runs
fi
timeout 12h venv/bin/python -u lora2/train.py --alpha 16 --data /workspace/work/lora2/data/think-glm.jsonl --out /workspace/work/lora2/out --export
echo "train exit $? $(date -u)"; sync
[ "${AUTOSTOP:-1}" = 1 ] && stop_pod
