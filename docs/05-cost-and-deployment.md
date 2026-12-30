# 05 — Cost and Deployment

Illustrative India pricing from the ChatGPT session (60 months, excluding GST). Not live quotes.

## 1. Laptop vs cloud desktop, 5 years

Assumptions: laptop ₹1.2 lakh; electricity ~₹250/month. Cloud = Azure D8as v5 (8 vCPU, 32GB RAM) Linux VM, Central India, ~₹15,433/month if always on.

| Cost | Local laptop | Cloud desktop (24/7) |
|---|---:|---:|
| Hardware / setup | ₹1,20,000 | ₹0 |
| Monthly | ~₹250 electricity | ₹15,433 |
| 5-year running cost | ₹15,000 | ₹9,25,980 |
| **5-year total** | **₹1,35,000** | **₹9,25,980** |

Cloud with shutdown when idle (hourly prorated, no extra disk/network):

| Usage | 5-year cost |
|---|---:|
| Local laptop | ₹1.35 lakh |
| Cloud 4 h/day | ₹1.71 lakh |
| Cloud 8 h/day | ₹3.21 lakh |
| Cloud 24 h/day | ₹9.26 lakh |

If the laptop is already bought, its marginal cost is only electricity, upkeep and eventual replacement — local is even cheaper.

## 2. Cloud GPU

Reference rates: IndiaAI compute portal NVIDIA L4 ~₹44.86/h on demand (cheaper reserved); Google L4 in Mumbai ~US$0.58/GPU-hour.

At ₹45/h (GPU rental only, no desktop):

| GPU usage | 5-year cost |
|---|---:|
| 2 h/day, 22 days/month | ₹1.19 lakh |
| 4 h/day, 22 days/month | ₹2.38 lakh |
| 8 h/day, 22 days/month | ₹4.75 lakh |
| 24/7 | ₹19.71 lakh |

## 3. Deployment model: local-first, cloud on demand

| Model | Best for |
|---|---|
| Local-first | Personal agents, daily use |
| Cloud-first | 24/7 agents, remote runs |
| **Hybrid (chosen)** | Local interaction + cloud agents only when needed |

```
Laptop (primary)                         Cloud (on demand)
- UI and interaction                     - Long-running agents
- Local agent runtime          <---->    - Parallel execution
- Local files and memory     delegate    - Larger LLMs and GPUs
- Local MoE model                        - Isolated environments
- Sensitive operations                   - Remote access
```

The OS decides where each task runs by cost, latency, privacy and available hardware (see the scheduler in [03-system-architecture.md](03-system-architecture.md)).

## 4. Cost hierarchy for intelligence

Send as little as possible to expensive models.

| Layer | Technology | Cost |
|---|---|---|
| 1. Event detection | OS events, webhooks, polling | Very low |
| 2. State management | SQLite, graph, rules | Very low |
| 3. Classification | Small local model | Near zero |
| 4. Summarisation | Local LLM | Low |
| 5. Routine execution | APIs, scripts, browser automation | Low–moderate |
| 6. Complex reasoning | Cloud frontier model | Only when needed |

## 5. Hardware in hand

Dev machine: Intel i5-14400, RTX 5060 Ti 16GB, 32GB RAM, running **Bluefin (Fedora 45, GNOME on Wayland, btrfs)** (migrated from Ubuntu per README D60; the final product will ship as its own Fedora bootc image, see [03-system-architecture.md](03-system-architecture.md) section 11).

With the finalized local MoE models (**Inkling-2-Mini** and **Qwen4-35B-A3B**) running with experts in system RAM and shared layers on GPU (D80), local inference uses only ~3–4 GB of GPU VRAM, leaving ample headroom for normal desktop use. Fine-tuning uses LoRA/QLoRA locally or rented cloud GPUs for larger runs — see [04-local-model-strategy.md](04-local-model-strategy.md).
