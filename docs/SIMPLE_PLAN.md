# Arivu: the simple plan

**Goal:** one central memory that every connected AI can read and write, plus a web page for the AIs that are not connected. Like Graphiti, but light, fast and small.

**Can we achieve it? Yes.** Much of the base already exists. Two things have limits, explained in section 4.

This plan is based on reading the code at `1548995`. Nothing was run or changed. [PLAN.md](PLAN.md) has the deeper technical detail; where the two differ, follow this one.

The new website and the one-link connection for every AI app are planned in [UI_PLAN.md](UI_PLAN.md).

## 1. How it will work

```mermaid
flowchart LR
  A[Connected AI<br/>Claude Code, Codex, others] <-->|MCP tools, skills, hooks| M[(Arivu<br/>one small database)]
  P[You paste a chat] --> W[Web page] <--> M
  W -->|Copy short version| B[AI that is not connected]
```

Three kinds of thing are stored:

| Thing | Meaning | Example |
|---|---|---|
| **Memory** | A note about one topic | "Arivu deployment" |
| **Fact** | One small true statement, with dates | "Arivu uses port 8000, since 14 Dec" |
| **Link** | A connection between two memories | "Arivu deployment" is part of "Arivu" |

## 2. What you asked for, and where we are

| You want | Today | Work needed |
|---|---|---|
| One central memory over MCP | Works | None |
| Add a memory | Works | None |
| Update or alter a memory | **Unsafe:** a long memory can lose everything after its first section | Fix first |
| Search memory | Works, but does not say which section matched | Improve |
| Link memories | Works: by hand and automatic | Use links during search |
| Give only the required facts | Partly: returns whole sections | Add the facts table |
| Skills | None for Arivu | Build |
| Hooks | None for Arivu | Build |
| Web: copy one or more memories, compressed | Works, but reads only the **first section** of each memory | Fix and improve |
| Web: paste or upload a chat | Works | Improve |
| Rephrase the chat into a memory | **Not really:** it picks lines by keywords such as "decided". It does not understand or rewrite | Add an AI writer |
| Append a chat to an existing memory | **Missing:** "update" replaces the old memory with the chat | Build |
| Split one chat into several memories | Basic | Improve with the AI writer |
| Link a chat to a memory | Automatic only | Let you choose |

## 3. Compared with Graphiti

| | Graphiti | Arivu |
|---|---|---|
| Database | A graph database (Neo4j, FalkorDB, Kuzu or Neptune) | One SQLite file, 6.7 MB today |
| Runs as | Python, plus the database | One Rust program, about 355 MB of memory now |
| Saving | Several AI calls for each item | None. The connected AI sends the facts along with the note |
| Old facts | Kept, with an end date | Same idea, copied from Graphiti |
| Search | Meaning + words + graph | Meaning + words + one step along the links |

**What we give up:** Graphiti can walk long chains of connections and builds its graph automatically from raw text. Arivu will follow one step, maybe two. That is normally enough for personal memory.

**The main trick:** when a fact changes, the old one is not deleted. It gets an end date.

> Port is 8000 (until 20 Dec) → Port is 9000 (now)

An AI asking "which port?" gets only 9000. The history stays available.

## 4. The limits

1. **Good rephrasing needs an AI model.** Arivu has none for writing; its built-in models only search. Someone must do the rewriting:

   | Option | Good | Bad |
   |---|---|---|
   | **A. Small online model with an API key** (recommended for the web page) | Best result, right on the page, keeps Arivu light | Small cost per chat, and the chat text goes to that company |
   | **B. Your connected AI does it** | No extra key; uses your current plan | Not instant: the chat waits until you ask that AI to process it |
   | **C. A model on this machine** | Fully private | Needs several more GB of memory, and is likely slow and weaker on 4 CPUs with no large graphics card. Not "small" |

   Plan: build B first because it needs nothing new, then A as an optional setting. With neither, today's keyword method stays as the fallback.

2. **Hooks work only in apps that support them.** Claude Code does. Codex needs a check. Chat websites have no hooks: there, a connected AI follows written instructions, which it can forget. An unconnected AI uses the copy page.

No memory system is 100% right. A search can miss, and an AI can write a fact wrongly. That is why the web page shows a preview before saving, and old versions are kept.

## 5. The pieces to build

### Tools (keep the same 5)
`memory_save`, `memory_search`, `memory_get`, `memory_recent`, `memory_forget`. No new tools, because every tool costs tokens in every chat. `memory_save` gets one new optional input: `facts`.

### Skills (one small set)

| You type | It does |
|---|---|
| `/remember` | Saves the important points. Searches first, so there are no duplicates |
| `/recall <topic>` | Brings back only the needed facts |
| `/update-memory` | Changes a fact or a section, and keeps the old version |
| `/link-memory` | Connects two memories |
| `/import-chats` | Turns chats waiting from the web page into memories |

### Hooks (three)

| When | What happens |
|---|---|
| Session starts | Loads a very short summary of the current project (about 300 tokens) |
| You send a message | Quick search. Adds up to 3 facts, **only if** the match is strong. Otherwise adds nothing |
| The AI finishes its work | Reminds the AI once to save new decisions |

If Arivu is down, hooks stay silent and never block you.

### Web page 1: Copy memory
1. Tick one or more memories.
2. Choose a size: short, medium or full.
3. Press **Copy** and paste into any AI.

**Technique:** each memory keeps a ready-made **short version**, written by the AI when it is saved. Copying is then instant, with no AI call. The copied text starts with one line telling the other AI what it is reading. If a memory has changed since its short version was made, the page says so.

### Web page 2: Paste a chat
1. Paste a chat or upload an export.
2. Passwords and keys are hidden first, before any AI sees the text. If hiding fails, it stops.
3. The AI splits the chat by topic and rewrites each part as a short, clear memory.
4. For each part you choose:
   - **New memory**
   - **Add to an existing memory** (adds; never replaces)
   - **New memory, linked to an existing one**
   - **Skip**
5. You see the before and after, then press **Save**.

Arivu suggests a choice for each part. You can change it.

## 6. The order of work

| Step | What | Done when |
|---|---|---|
| **1. Make it safe** | Back up. Fix the bug that cuts long memories. Make import add instead of replace. Make hiding of secrets stop on failure | A 5-section memory keeps every section after append, edit and import |
| **2. Copy page** | Read the whole memory. Add short versions | Copying 3 long memories includes facts from every section |
| **3. Skills and hooks** | The five skills and three hooks | A fact saved in one session is found in a new session without you asking |
| **4. Facts with dates** | Facts table, end dates, one-step links in search | After a change, search gives the new fact only, and the history shows the old one |
| **5. Paste page** | AI writer (B, then A), split, add, link, preview | A test chat with 3 topics becomes 3 correct memories, with all key facts kept |
| **6. Prove it** | A test of about 50 real questions. Green checks on GitHub | The right memory is in the top 3 at least 9 times out of 10 |

**Size and speed targets:** search under 0.05 seconds, memory use under about 400 MB, still one program and one database file. These are targets, not measured results.

**Left out to keep it small:** a separate graph database, a second vector database, a learning/approval queue, and a visual graph screen. Any of them can come later.

## 7. What you need to decide

1. **Who rewrites pasted chats on the web page?** Your connected AI, or a small online model with an API key? Steps 1 to 4 do not depend on this.
2. **Which AI apps do you use?** This decides which hooks to build after Claude Code.
