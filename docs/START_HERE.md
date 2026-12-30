# Start here: Arivu handover

Written 30 Dec 2026, to continue on a new machine. Read this first, then the plans.

## What Arivu is for (the owner's own goal)

- **One central memory** for every AI connected to it, through MCP.
- Skills and hooks to **add, change, update, search and link** memory, and to give back **only the needed facts**.
- A web page to **copy one or more memories**, compressed, for AIs that are not connected.
- A web page to **paste a chat or an export**. It is rewritten as memory, and can be added to an existing memory, split, linked, or saved as new.
- Like **Graphiti**, but light, fast and small.
- For **every AI chatbot that supports MCP**, not only coding agents. Address and key together in **one link**, with a separate page explaining how to connect.
- A **completely new website**, using Impeccable and shadcn/ui.

## How to work with the owner

- Use simple, everyday English. Short answers.
- Keep the scope to the goal above. An earlier, bigger plan was "too much".

## The plans

| File | What it is |
|---|---|
| [SIMPLE_PLAN.md](SIMPLE_PLAN.md) | The main plan: what works, what is missing, the order of work |
| [UI_PLAN.md](UI_PLAN.md) | The new website and the one-link connection |
| [PLAN.md](PLAN.md) | Technical detail and bug locations. Its "reflect loop" (a learning and approval queue) is **left out** for now |
| [HANDOFF.md](HANDOFF.md), [REBUILD.md](REBUILD.md) | Older notes on the current code and setup |
| [MORNING.md](MORNING.md) | An older test report. Partly misleading; see PLAN.md |

## Where things stand

- **No new code has been written.** Only plans.
- The code on this branch is the old version: Rust server, 5 MCP tools, SQLite, old website.
- Findings come from reading the code. The bugs have not been reproduced by running it.
- No chatbot has been tested with Arivu by link.
- CI fails on ShellCheck only.

**Do not use yet on long memories:** `append`, section edits, web edits, and web import with "update". They can cut or overwrite a memory.

## Decided, and still open

| Topic | Status |
|---|---|
| Goal, one link per connection, new website, Impeccable + shadcn/ui | **Decided by the owner** |
| Continue on a new machine | **Decided by the owner** |
| Fix memory safety first | Suggested, not confirmed |
| One separate link per app; no OAuth at first | Suggested, not confirmed |
| Look: palm leaf and thread, green and marigold, Anek font | Suggested, not confirmed |
| Who rewrites pasted chats: the connected AI, or a small online model with a key | **Open** |
| Permanent public `https` address | **Open.** Needed before links are made |
| Which AI apps are used besides Claude Code | **Open** |
| Keep the old code and improve it, or write the server again | **Open.** Suggested: keep it; search, storage and the 5 tools already work |

## Order of work

1. Safe memory: stop edits and imports from cutting or overwriting.
2. One link: per-app keys, turn off, keys hidden from logs, flexible MCP.
3. Design base, then the Memories and Connect pages.
4. Copy page and short versions.
5. Skills and hooks.
6. Facts with dates.
7. Add-a-chat page.
8. Test with about 50 real questions, then finish.

## Set up the new machine

You need git, Rust 1.92, C/C++ build tools and `pkg-config`. Node is needed later for the new website.

```bash
git clone -b arivu-v2-handover https://github.com/EswaranS-06/Arivu.git
```

```bash
cd Arivu && cp .env.example .env && cargo build --release
```

```bash
./target/release/second-brain init-token
```

Set `ALLOWED_HOSTS` in `.env` to the real address. The search models download on first start. [REBUILD.md](REBUILD.md) has the full steps.

**Old memories are not in this repo,** because it is public. They are in the private zip. To restore, stop Arivu, copy `memory.db` into `data/`, then start it. Make a new key on the new machine.

### Claude Code add-ons

Caveman (short replies) was installed on the old machine:

```bash
claude plugin marketplace add JuliusBrussee/caveman && claude plugin install caveman@caveman
```

Impeccable and Hallmark are already in `.agents/skills`. shadcn/ui is added when the website is built.

## First message to give the AI on the new machine

> Read docs/START_HERE.md, docs/SIMPLE_PLAN.md and docs/UI_PLAN.md. Ask me the open questions, then start with step 1.
