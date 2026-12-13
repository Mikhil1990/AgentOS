# 01 — Market Landscape

Source: ChatGPT session research. Not yet verified.

Key point: **most companies build AI agents that operate computers. Very few redesign the computer itself around agents as first-class users.** Screen navigation is fast becoming a model capability. Infrastructure, state and workflow ownership look more durable.

## 1. Players by category

### A. Agent-native operating systems (closest to our idea)

| Company | Focus |
|---|---|
| **Tilo** (reported YC Fall 2026) | Linux-based OS where agents are users. Apps expose typed actions through MCP. Many agents share one workspace. Actions are attributed and can be undone. Humans and agents use the same app state. |
| **Simular (Sai)** | Agent that operates a full computer: browser, desktop apps, terminal. Persistent environments, learns repeated workflows, human approvals, background runs. Makes computers autonomous; does not replace the OS. |

### B. Computer infrastructure for agents ("agents need their own computers")

| Company | Focus |
|---|---|
| Orgo | Persistent cloud desktops for agents; clone, snapshot, APIs |
| Scrapybara | Cloud computer environments (many OSes, browser sessions) |
| Cua (trycua) | Open-source computer-use infra: desktops, SDKs, benchmarks |
| Nen | Isolated Windows cloud desktops via API, for legacy GUI apps |

### C. Browser as the agent environment

| Company | Focus |
|---|---|
| Browserbase | Scalable cloud browser sessions |
| Browser Use | Open-source; makes websites usable by agents |
| BrowserOS | Open-source AI-native browser |
| Skyvern | Browser workflow automation |
| MultiOn | Agents that do web tasks |

### D. Computer-use models

| Company | Focus |
|---|---|
| Anthropic | Claude Computer Use (screenshot, mouse, keyboard) |
| OpenAI | Operator / computer-use agents |
| Google | Project Mariner (web navigation agents) |

### E. Enterprise automation incumbents

| Company | Focus |
|---|---|
| UiPath | Agentic automation + RPA |
| Microsoft | Copilot Studio + Power Automate |
| Automation Anywhere | AI agents + process automation |
| H Company | Action-oriented AI, computer use |
| Cyberdesk | Learns and replays desktop workflows on legacy Windows apps, so agents do not reason through every click |

## 2. What an agent-native computer needs

Most companies build only one or two of these layers.

```
        Agent identity and permissions   (who acts, what can it touch)
                       |
   +---------------+---------------+---------------+------------------+
   | Agent runtime | Shared memory | Action        | Security and     |
   | (schedule,    | (context,     | interface     | recovery (sandbox,|
   |  lifecycle)   |  history)     | (APIs, MCP,   |  audit, rollback, |
   |               |               |  GUI)         |  approvals)       |
   +---------------+---------------+---------------+------------------+
                       |
        Computer substrate (Linux / Windows / browser / VM / files)
```

## 3. Companies to study first

| Company | What to learn |
|---|---|
| Tilo | Agent-native OS architecture |
| Simular | Autonomous computer execution |
| Cua | Open-source computer infra |
| Orgo | Persistent agent computers |
| Browserbase | Browser execution infra |
| Cyberdesk | Learn and reuse workflows |
| UiPath | Enterprise reliability and governance |

## 4. Tilo in depth (main competitor)

### What Tilo does

Thesis: **one shared computer where humans and agents work on the same app state through the same actions.**

- Apps expose typed actions (MCP), resources and views. No screenshots needed.
- Shared workspaces for many agents and people.
- Every change has an author and can be undone.
- Agents get explicit permission grants.
- Workspaces sync across devices (Automerge, iroh).
- Stack (reported): Rust, Automerge, iroh, Wayland parts, Fedora bootc.
- Already supports standalone local use, headless mode, cloud hosting and small-model execution. So **"local-first + small LLM" alone is not a differentiator.**

Tilo UX principles:
1. A good computer is quiet first. No AI clutter when it is not needed.
2. The app does not own the work. Files and notes belong to the workspace.
3. People and agents use the same capabilities.
4. Careful human UI design (layouts, navigation, accessibility guidelines).

Tilo also has contextual app actions, agent task assignment and generated app UIs.

Links: tilo.so, tilo.so/docs/development/architecture/, tilo.so/docs/developers/sdk/, tilo.so/docs/concepts/, tilo.so/docs/developers/interface-guidelines/

### Tilo vs our idea

| Dimension | Tilo | Our Ambient OS |
|---|---|---|
| Philosophy | Collaborative human-agent computing | Intent-aware personal computing |
| Core abstraction | Shared workspace | The person and their context |
| Default desktop | Quiet, familiar desktop | Adaptive desktop that follows intent |
| AI presence | Optional collaborator | Built-in OS intelligence |
| Agent role | Collaborator | Background operator, acts on request |
| Information | Shared app state | Relevant info surfaced proactively |
| Existing apps | Native app ecosystem + compatibility | Control existing apps even without agent APIs |
| Hardware | Device-level compute | Hardware-aware scheduling is a major focus |
| Goal | Natural collaboration with agents | Less effort to run a computer and manage work/life |

### Where we can be different

- Local OS intelligence model tuned for OS work.
- Intent-aware desktop composition.
- Attention management (what deserves the user's attention now).
- Hardware-aware execution: local CPU/GPU/RAM vs cloud, memory-aware model loading.
- OS-level automation across existing apps.

### What to borrow from Tilo

Shared state across apps, typed app actions, agent identities with scoped permissions, history and undo, Linux compatibility.

**Advice from the session:** read Tilo's open-source code before you build overlapping parts (resource / action / workspace model). Do not build "a slightly different Tilo".
