# RunPod: track the LoRA run and get the results (no local GPU needed)

The training runs on a rented RunPod pod. Your machine only watches it and copies files.

**This repo is public.** No key is written here. The RunPod API key is in `docs/runpod-keys.local.md`, which git ignores. Copy that file from the laptop by hand (USB, password manager, encrypted message). If you lose it, create a new key in the RunPod console under Settings, API Keys.

## Fixed facts

| Item | Value |
|---|---|
| Network volume (keeps all files between pods) | `gemma31b-vol`, id `wggleccr1u`, 100 GB, data centre `EU-SE-1` |
| Image | `runpod/pytorch:1.0.3-cu1281-torch291-ubuntu2404` |
| Training GPU | `NVIDIA A40`, 0.59 USD/h |
| Work folder on the volume | `/workspace/work` |

The volume keeps its old name from an earlier project. It now holds only AgentOS files.

## One-time setup on a new machine

1. Install `runpodctl`: `wget -qO- cli.runpod.net | sudo bash` (the laptop has version 3.1.1).
2. Copy the `toml` block from `docs/runpod-keys.local.md` into `~/.runpod/config.toml`.
3. Make your own SSH key and add it to the account:

```bash
ssh-keygen -t ed25519 -f ~/.ssh/runpod -N ""
runpodctl ssh add-key --key-file ~/.ssh/runpod.pub
```

A pod reads the account keys **only when it starts**. A pod that was already running when you added your key will refuse it. For that pod, use the web terminal in the RunPod console (pod, Connect). This was not tested.

## Track a run

```bash
runpodctl pod list                 # running pods; an empty list means nothing is billing for GPU
runpodctl pod get <pod-id>         # desiredStatus RUNNING or EXITED
runpodctl user                     # balance left
runpodctl ssh info <pod-id>        # host and port for SSH
```

Read the training log (host and port from `ssh info`):

```bash
ssh -i ~/.ssh/runpod -p <port> root@<host> 'grep -a -E "^step|val loss|train exit|Error" /workspace/work/train.log | tail'
```

Each `step N/364` line shows the loss, tokens per second, time used and GPU memory.

The pod **stops itself** when training ends, also when training fails. So an empty `pod list` means "finished or failed". Read `train.log` to know which: `train exit 0` is success.

## Get the results

The files stay on the volume after the pod stops. To copy them, start a small pod on the same volume, copy, then delete it.

```bash
runpodctl pod create --name fetch --image runpod/pytorch:1.0.3-cu1281-torch291-ubuntu2404 \
  --gpu-id "NVIDIA RTX A5000" --network-volume-id wggleccr1u --data-center-ids EU-SE-1 --ports '22/tcp' --wait
# 0.27 USD/h. If none is free, use "NVIDIA A40". CPU pods (--compute-type cpu) had no stock on 2026-12-20.

rsync -rlt --no-owner --no-group --no-perms -e "ssh -i ~/.ssh/runpod -p <port>" \
  --exclude 'ckpt-*' --exclude resume.pt \
  root@<host>:/workspace/work/out root@<host>:/workspace/work/train.log training/lora-2026-12-20/

runpodctl pod delete <pod-id>      # do not forget: it bills until deleted or stopped
```

| File | What it is |
|---|---|
| `out/gguf/gguf-lora-f16.gguf` | The adapter for llama.cpp (`llama-server --lora`) |
| `out/adapter/` | The same adapter in PEFT form |
| `train.log` | Loss, speed, held-out loss before and after |

## Resume or restart the run

`train.py` saves `out/resume.pt` every 36 steps (10%) and continues from it. To resume, start an A40 pod with the command above (change the GPU id), then:

```bash
ssh -i ~/.ssh/runpod -p <port> root@<host> \
  'cd /workspace/work && setsid nohup bash train.sh > train.log 2>&1 < /dev/null &'
```

A run stops itself after 11 hours at most. To start from zero, remove `/workspace/work/out` first.

The setup (`setup_pod.sh`), the venv, the model file and the training data are already on the volume. You need a Hugging Face token (`HF_TOKEN`) only to run `setup_pod.sh` again.

## Scripts

All are in `training/lora-2026-12-20/scripts/`: `setup_pod.sh`, `train.sh`, `train.py`, `render_check_pod.py`.
