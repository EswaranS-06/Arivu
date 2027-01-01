# Arivu build plan

Status: planning finished on 1 January 2027, waiting for the owner to approve stage 0. Progress is in [`STATUS.md`](STATUS.md).

This repository is public. Keep real memories, keys and private addresses out of it.

## 1. What we are building

One small program that gives every AI the same memory, and a website to read, write and check that memory.

| Decided by the owner | Choice |
|---|---|
| Language | Blood |
| AIs | Every AI that supports MCP or connectors: coding agents, Claude, ChatGPT, Gemini, Grok and others |
| Public address | Cloudflare Tunnel |
| Search | Words and links, then meaning, with a small model that also finds links |
| Users | One owner |
| AI changes | Happen at once, with undo and Trash |
| Old memories | Start empty. Import later if needed |
| Website | Works like Obsidian, but light. Professional, minimal, elegant |
| Coding | Sonnet and Haiku write the code |

Not in the first version: several users, file attachments, plugins, mobile apps, folders, and a chat AI inside Arivu.

## 2. What was tested before planning

| Test | Result |
|---|---|
| Blood 0.0.30 on this server | Built a database program in 31 seconds. The program is 4.4 MB |
| Blood's own SQLite (`bsqlite`) | Word search works, and normal SQLite opens the file without errors |
| Blood's MCP web package | All 21 tests passed |
| Small model for meaning | See below |

The model test used 84 real memories. For 42 of them, half of the text was used to find the other half. The score is how often the right memory was in the top 5.

| Method | Right memory in top 5 | Size |
|---|---|---|
| Words only | 90% | 0 |
| Words and the old model (`bge-small`) | 95% | 274 MB on disk, with its reranker |
| Words and `potion-retrieval-32M`, full size | 95% | 129 MB |
| Words and `potion-retrieval-32M`, shrunk | 95% | **16 MB** |

We use the shrunk one: 256 numbers per word, one byte each. All of its tests took 0.2 seconds, against 57.5 seconds for the old model. It is a lookup table and not a neural network, so Blood can run it without extra libraries. Its licence is MIT.

Limits of this test: it is small, it is automatic, and all the text was in English. Tamil was not tested, and the model is not expected to handle it well. Word search still works for Tamil only if stage 3 proves that it splits the words correctly.

## 3. How it fits together

```text
Coding agents --- key ------------+
                                  |
Web chatbots -- Cloudflare Tunnel +--> Arivu (one Blood program) --> one SQLite file
                 (login or key)   |      - MCP                       one model file
Owner's browser -- private -------+      - website
                                         - search and links
```

- One process. No separate database, search server, Node or Python when it runs.
- Cloudflare handles `https`. Blood's own encryption is not audited, so it is not used for the public connection.
- Only the MCP address and the login pages are public. The rest of the website stays on the private network.
- The Blood version is locked to 0.0.30. It changes only when the owner agrees and all tests pass.

### Code layout

| Folder | Contents |
|---|---|
| `app/` | Start-up, settings, command line |
| `core/` | Memories, versions, links, merge, Trash. No web code |
| `search/` | Words, meaning, ranking, link suggestions |
| `mcp/` | The tools AIs call |
| `auth/` | Keys, owner login, OAuth |
| `web/` | Website routes, plus plain HTML, CSS and JavaScript files |
| `tools/` | Model shrinking script, used once and not at run time |
| `tests/` | Whole-program tests |

## 4. Memory rules

A memory has a title, Markdown text, and links written as `[[Title]]`.

1. Every change saves the old version first, in the same database step. If one fails, both fail.
2. Each version records who made it: the owner, or which AI connection.
3. An update must name the version it read. If the memory changed since then, Arivu refuses and returns the newer text, so two AIs cannot overwrite each other.
4. Remove moves a memory to Trash. Only the owner can empty Trash, on the website.
5. Merge writes one combined memory and moves the others to Trash. Links to them lead to the combined one. One undo reverses the whole merge.
6. Renaming a memory updates the links that point to it.
7. A link to a memory that does not exist yet is kept and shown as "not written yet".

### Tables

| Table | Holds |
|---|---|
| `memory` | Title, text, version number, dates, Trash date, merged-into |
| `version` | Every old copy, who changed it, and which group of changes it belongs to |
| `link` | From, to, the written title, and whether the target exists |
| `passage` | Parts of each memory, with the numbers used for meaning |
| `passage_words` | Word search index (FTS5) |
| `connection` | Name, key fingerprint, permission, last used. Never the key itself |
| `login` | Owner password fingerprint and sessions |
| `oauth` | Apps, short-lived codes and tokens, stored as fingerprints |

## 5. MCP tools

| Tool | What it does |
|---|---|
| `memory_search` | Finds the needed passages only. Returns titles, short text, links and version numbers |
| `memory_read` | Reads one or more memories, or one section |
| `memory_create` | Saves a new memory. Warns if a very similar one exists |
| `memory_alter` | Changes one exact piece of text or one section |
| `memory_update` | Replaces the whole text or the title |
| `memory_append` | Adds to the end, or to a section |
| `memory_link` | Adds or removes a link, or lists links and suggestions |
| `memory_merge` | Joins two or more memories into one |
| `memory_remove` | Moves to Trash. Its description says: only when the user asks |
| `memory_undo` | Reverses a change |

- Each connection is either "Read only" or "Read and change". A read-only connection does not see the changing tools.
- Replies are short by default, so they cost the AI few tokens.
- Two ready prompts: "Save this chat" and "Tidy pasted chats".
- Before stage 5, check whether ChatGPT still needs tools named `search` and `fetch`. If so, add them as other names for the same work.

## 6. Connecting every AI

| Way in | For | Note |
|---|---|---|
| Address and key in a header | Claude Code, Codex, OpenCode, Claude web, others | The simplest way |
| Login (OAuth 2.1 with PKCE) | ChatGPT, Claude web, others | ChatGPT does not accept plain keys |
| Local command (`arivu stdio`) | Tools that only start local programs | Passes messages to the running server |
| Secret address | Apps with no header and no login | Off by default, because an address can leak through logs and history |

Gemini and Grok websites: how they connect was not confirmed. Stage 5 checks each one before the website shows steps for it.

"Every AI that supports MCP" cannot be tested fully. We test the named apps and follow the standard for the rest. Very old apps that only use the retired HTTP+SSE method are not supported by Blood's package.

## 7. Search and links

1. Find by words (BM25) and by meaning, then combine the two rankings.
2. Raise an exact title match to the top.
3. Add close neighbours through links when there is room.
4. Return only the best passages, within a size limit the AI can change.

Link suggestions come from two places: a memory's title appearing in another memory's text, and closeness in meaning. Arivu suggests links to the AI when it saves, and to the owner on the website. It never changes text on its own. Suggested links appear as dashed lines on the map if the owner turns them on.

## 8. Website

Picture: open [`design/mockup.html`](design/mockup.html) in a browser. It is a drawing for approval, not product code. Its memories are made up.

### Feel

Professional, minimal and elegant. Quiet greys, one blue-green used only for links and the selected memory on the map, one typeface, thin lines, no decoration. It follows the device's light or dark setting.

### Screens

| Screen | What the owner does there |
|---|---|
| Memory | Read and edit. Links in, suggestions and a small map are on the right |
| Search (Ctrl K) | Find a memory or run a command without the mouse |
| Map | Browse linked memories, follow connections, see which ones have none. Also available as a list |
| Changes | See who created, changed, merged or removed what. Undo |
| Connected AIs | Copy the connection steps for each AI, see if it works, turn it off |
| Paste a chat | Save it as it is, or leave it for a connected AI to tidy |
| Copy | Pick memories and copy them as one short text for an AI that cannot connect |
| Trash | Bring back, or remove for good after a clear confirmation |
| Sign in | Password, with an optional authenticator code |

"Working" on Connected AIs means that the AI has really called Arivu, and the page shows when. It is never shown just because a key exists.

### Design values

| Role | Light | Dark |
|---|---|---|
| Page | `#FFFFFF` | `#17191C` |
| Side bar | `#F5F6F7` | `#1D2023` |
| Text | `#1A1D21` | `#E6E8EA` |
| Quiet text | `#5B626B` | `#9DA4AC` |
| Lines | `#E3E6E9` | `#2C3035` |
| Link | `#1D5C74` | `#8CC3D8` |

- Typeface: Schibsted Grotesk, stored in Arivu (46 KB). Reading text is 16 px, controls are 14 px.
- Reading width stops at 680 px. Spacing uses steps of 4 px.
- Motion only answers an action, lasts at most 200 ms, and respects the reduced-motion setting.

### Light by design

- Plain HTML, CSS and JavaScript modules. No React, no build step, no outside files.
- The editor is a normal text box with `[[` suggestions and a preview. No heavy editor library.
- The map runs only while it is open, and stops when it settles. Over 500 memories, it starts from one memory and its neighbours.
- On a phone, the side bar becomes four buttons at the bottom.

### Every screen must also cover

Empty, loading, error, offline and "changed by someone else while you were editing". Everything works by keyboard. Text contrast meets WCAG 2.2 AA. Unsaved writing is kept in the browser until it is saved.

## 9. Safety

- Keys are shown once and stored as fingerprints. Each connection can be turned off alone.
- Login codes work once and expire quickly. Return addresses must match exactly.
- Memory text is treated as untrusted: no raw HTML, and a strict content policy on the website.
- Limits on request size, and on calls per connection. Keys and memory text never go into logs.
- A backup runs every night. Normal SQLite checks it, so Blood is not the only program vouching for the data. Keep 14 days and test a restore.
- Text inside a memory could try to give orders to an AI that reads it. Tool replies mark it as stored data. This lowers the risk but does not remove it.

## 10. Who builds what

| Role | Model | Work |
|---|---|---|
| Lead | The main session, on Sonnet to save usage | Writes each task, reviews each change, runs the checks, talks to the owner |
| Builder | Sonnet | Blood code, database, search, login, map, hard bugs |
| Helper | Haiku | HTML and CSS from the mockup, test data, simple tests, connection steps, documents |

Rules for every task:

1. One task has one goal, a fixed list of files, and a check that proves it is done.
2. Two agents never edit the same file at the same time. Separate pieces run in parallel.
3. Before writing Blood, the agent reads Blood's own skill guide and a working example from the package it uses. Blood is too new to write from memory.
4. Each task ends with `blood check`, its tests, and a short report.
5. If an agent fails the same check twice, it stops. Haiku's task goes to Sonnet, and Sonnet's goes to the lead.
6. A second Sonnet, which did not write the code, reviews the memory rules and login code.

## 11. Stages

Each stage ends with something the owner can try. The next one starts only when the check passes.

### Stage 0: Prove the risky parts

| Task | Model |
|---|---|
| Project skeleton, locked Blood version, one command that runs all checks | Sonnet |
| Stop the program suddenly 200 times while it is writing, then check the file with normal SQLite | Sonnet |
| Shrink the model and load it in Blood. Compare its results with the Python version | Sonnet |
| Made-up test memories and questions, safe for a public repository | Haiku |

**Check:** no saved memory is lost in the 200 stops, and the model gives the same results.
**If Blood's SQLite loses data:** use normal SQLite from Blood instead. **If Blood itself blocks us:** stop and ask the owner about Rust.

### Stage 1: Memory core

| Task | Model |
|---|---|
| Tables, create, read, update, alter, append, versions | Sonnet |
| Links, rename, merge, Trash, undo | Sonnet |
| Tests for each rule in section 4, including two writers at once | Haiku writes the simple ones, Sonnet the rest |
| Independent review | Second Sonnet |

**Check:** every rule in section 4 has a passing test.

### Stage 2: First AI connected

| Task | Model |
|---|---|
| MCP server with the ten tools, keys and permissions | Sonnet |
| `arivu stdio` | Sonnet |
| Connection steps for coding agents | Haiku |

**Check:** Claude Code and one other coding agent share a memory. One saves it, the other finds it.

### Stage 3: Search and links

| Task | Model |
|---|---|
| Word search, meaning, combined ranking, size limit | Sonnet |
| Link suggestions and the similar-memory warning | Sonnet |
| 50 test questions, and a Tamil word-splitting test | Haiku |

**Check:** the right memory is in the top 5 for at least 90% of the 50 questions, and word search is not made worse by adding meaning.

### Stage 4: Website

| Task | Model |
|---|---|
| Website routes, sign-in, safe Markdown | Sonnet |
| Base styles, side bar, Memory, Changes, Trash | Haiku, from the mockup |
| Editor with link suggestions, Ctrl K, map | Sonnet |
| Connected AIs, Paste, Copy | Haiku for the pages, Sonnet for the logic |
| Design and accessibility check with Impeccable | Lead |

**Check:** each screen is compared with the mockup on a desktop and a phone, in light and dark, and used by keyboard only. The owner approves it.

### Stage 5: Web chatbots

| Task | Model |
|---|---|
| OAuth login and permission page | Sonnet |
| Independent security review | Second Sonnet |
| Check Gemini, Grok and other apps, then write their steps | Haiku researches, lead confirms |
| Cloudflare route | The owner approves the address, the lead guides |

**Check:** ChatGPT and Claude web each save and find a memory. A turned-off connection is refused at once.

### Stage 6: Finish

| Task | Model |
|---|---|
| Start by itself after a reboot, nightly backup, restore test | Sonnet |
| Speed and memory test with 5,000 made-up memories | Sonnet |
| README and help pages | Haiku |
| Final review of everything | Lead |

**Check:** a restore works on an empty folder, and the targets below are measured.

The old Arivu keeps running until this stage passes. It is turned off only when the owner says so.

## 12. Targets

These are goals to measure in stage 6, not results.

| Target | Goal |
|---|---|
| Memory used by the server | Under 150 MB |
| Start time | Under 1 second |
| Search with 5,000 memories | Under 50 ms on the server |
| First website load | Under 150 KB, font included |
| Program and model together | Under 40 MB |

## 13. Main risks

| Risk | What we do |
|---|---|
| Blood is about three weeks old and changes almost daily | Lock the version, keep the code simple, move versions only on purpose |
| Blood's safety checks can still miss mistakes | Sudden-stop tests, outside checks of the data file, nightly backups |
| Sonnet and Haiku do not know Blood well | Small tasks, its own guide first, compile often, stop after two failures |
| A chatbot changes its connection rules | Follow the standard, and keep the steps for each app in one easy file |
| The project grows too big again | Anything outside section 1 needs the owner's yes |

## 14. Needed from the owner

1. Approve this plan and the look.
2. Before stage 5: choose the public address, such as `memory.your-domain`.
3. Before stage 5: sign in to ChatGPT and Claude web for the connection test.
