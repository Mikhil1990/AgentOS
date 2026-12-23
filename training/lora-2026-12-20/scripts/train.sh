#!/usr/bin/env bash
# Full run on the pod. Resumes from out/resume.pt. Stops the pod at the end, pass or fail.
#   setsid nohup bash /workspace/work/train.sh > /workspace/work/train.log 2>&1 < /dev/null &
cd /workspace/work
export UV_LINK_MODE=copy HF_HOME=/workspace/work/hf PYTORCH_CUDA_ALLOC_CONF=expandable_segments:True
timeout 11h venv/bin/python -u train.py --out /workspace/work/out --export
echo "train exit $? $(date -u)"; sync
if [ "${AUTOSTOP:-1}" = 1 ]; then
  # The pod id and API key exist only in the environment of the container's first process.
  eval "$(tr '\0' '\n' < /proc/1/environ | grep -E '^RUNPOD_(POD_ID|API_KEY)=' | sed 's/^/export /')"
  runpodctl pod stop "$RUNPOD_POD_ID" || runpodctl stop pod "$RUNPOD_POD_ID"
fi
