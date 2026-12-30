# 02 — Product Vision: Ambient OS

## 1. Thesis

> An operating system that understands your context, manages your attention, and gives you an assistant that can act across your computer when you ask.

It moves from **user-operated computing** to **intent-aware computing**. Humans and agents are both first-class users. The interface adapts to whoever operates the computer.

The user should not have to:
- remember which app holds something,
- search many websites,
- know how to complete a process,
- keep checking whether something changed,
- pay a frontier model for routine work.

Three base ideas:
1. **Intent is the main way to interact.** Users do not need to know the computer's internals.
2. **The desktop adapts.** Apps, tools and info appear based on what the user does.
3. **Autonomous but controllable.** The OS can manage itself; the human keeps authority.

## 2. Interaction model: ambient awareness, action on request

Chosen direction: **Ambient OS + adaptive assistant**. Proactive in *understanding*, user-directed in *execution*.

```
 1. Ambient awareness  ->  2. Adaptive surfacing  ->  3. Conversation  ->  4. Action on request
 (always on, cheap)        (selective)                (user asks)          (plan, approve, execute, verify)
```

1. **Ambient awareness** — understands open work, projects, documents, pending issues, commitments in the background.
2. **Adaptive surfacing** — brings forward what matters, at the right time.
3. **Conversational assistance** — "What is happening with my PF transfer?", "What did I miss on this project?", "Prepare the changes for deployment."
4. **Action on request** — plans and runs through APIs, scripts, local agents or computer interaction. Asks for approval when an action has real consequences.

Design rule: **keep awareness, recommendation and execution separate.** Awareness can be continuous. Recommendations are selective. Execution follows the user's intent and permissions. It does not launch expensive agents to fix everything on its own.

## 3. Attention management

Classic OSes manage CPU, RAM, storage, processes. This OS also manages **human attention**. It answers:
1. What is happening in the user's work or life?
2. What deserves attention?
3. What info is needed to decide?
4. What is the cheapest reliable way to resolve it?

**Personal Context and Attention Engine**

```
 Personal context graph (projects, documents, people, commitments, problems, preferences)
                 |
 Attention engine (importance, urgency, relevance, uncertainty, user preferences)
                 |
   +-------------+--------------+-------------+------------------------------+
   | Surface     | Recommend    | Automate    | Escalate                     |
   | (show it)   | (suggest it) | (safe only) | (stronger model or human)    |
   +-------------+--------------+-------------+------------------------------+
```

## 4. Worked example: stuck EPFO transfer

Today the user must remember the issue, open EPFO, find the section, check grievance status, read the reply, decide on follow-up.

In Ambient OS, on Monday morning the home view shows:
- "EPFO transfer — awaiting verification. The grievance was disposed of, but the reply says source and destination records still need verifying. **This does not prove the transfer is complete.** Ask me to check the latest status."
- Other relevant work context (for example, ongoing agent-orchestration design work).
- The assistant asks: "Want me to look into either of these?"

The OS did not automate the whole EPFO website. It remembered the history, understood the state, found the next useful step and showed it. That is far cheaper than a frontier agent clicking through the site.

How it runs cheaply:
- Store the earlier grievance reply.
- Local model extracts the open issue and the expected verification.
- Deterministic scheduler decides when to check again.
- If an official status page or data source exists, check it.
- If login or CAPTCHA blocks it, ask the user.
- Small model summarises new evidence.
- Call a large model only when the reply is unclear or needs complex reasoning.

**Evidence and provenance are first-class.** The system must never claim progress it has not seen.

## 5. Adaptive desktop

Example flow:
- **Coding** → IDE and terminal are primary; repo context, build/test agents, resource monitor when needed.
- **Reading a PDF** → document is primary; notes and references nearby; research agent can extract info; dev tools hidden.
- **Idle** → the OS gets out of the way.

The OS separates *suggesting* a change from *making* it. Users can lock layouts and preferences. The traditional desktop, terminal and shortcuts always stay available.

| Activity | Traditional OS | Ambient OS |
|---|---|---|
| Open an app | Find and click | Describe what you want |
| Find files | Browse folders | Search by meaning and context |
| Multitask | Manage windows | Delegate tasks to agents |
| Install software | Download and install | Request a capability |
| Maintenance | Troubleshoot by hand | OS diagnoses and proposes fixes |
| Resource management | Task Manager | Smart resource allocation |

Two interaction modes on one computer: the user can open apps normally, ask an agent to do a task, see what agents do, interrupt or redirect them, inspect changes before accepting, and switch between manual and autonomous work.

Example: "Prepare my dev environment for this repo" → OS reads the repo, finds dependencies, checks installed software, proposes the setup, creates an isolated env, installs, verifies. Each step can be inspected.

Desktop style options (open): AI-enhanced desktop / intent-driven desktop / **adaptive hybrid (recommended)** — familiar desktop when wanted, intent workspace when needed.

## 6. Personalisation

Different people should see different desktops.

| User | OS puts first |
|---|---|
| Developer | Repos, builds, code reviews, deployments |
| Business owner | Revenue, customers, payments, obligations |
| Student | Deadlines, study material, progress |
| Project manager | Risks, pending approvals, deliverables |

Use an **explicit, editable user profile**: role, active projects, key relationships, preferred info density, notification frequency, risk tolerance for automation, preferred level of autonomy.

Rules: learn preferences over time, but never silently infer sensitive personal attributes, and never assume old info is still current.

## 7. Positioning

Not "another AI desktop with a chatbot in the corner". The most valuable future computer may be the one that makes you **open fewer apps, do fewer searches, remember fewer things, and spend less time working out what to do next.**

Relationship with existing apps:
- Apps stay the tools people use.
- The OS understands how they relate.
- The assistant is the shared interaction layer.
- Local intelligence handles routine understanding; expensive models only when needed.

## 8. First prototype scope

**Order changed by README D62.** The first version for daily use is action on request, and it is now built and running daily on Fedora: a desktop app where you type a request, answer clarifying questions mid-run, approve or deny every change, undo actions, store personal data once, save reusable workflows across files, documents, spreadsheets, web forms, email and calendar, and inspect every run on a visual timeline (D62–D108).

The next layers build on top of this daily-use foundation:

1. **Context Graph** — ongoing activities, projects, documents, unresolved matters.
2. **Attention Engine** — what to show, when and why.
3. **Adaptive Desktop & Own OS Image** — intent-aware surfaces on a dedicated Fedora bootc image.
