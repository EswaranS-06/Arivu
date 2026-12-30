# Arivu: new website and connection plan

**Goal:** throw away the old website and build a new one with shadcn/ui, designed with Impeccable. Any AI app that supports MCP connects with **one link**.

**Can we do it? Yes.** The limit is not Arivu: some AI apps do not allow custom MCP at all, or only on certain plans (section 3).

Plan only. Nothing has been built. It sits on top of [SIMPLE_PLAN.md](SIMPLE_PLAN.md).

---

# Part A: Connecting any AI

## 1. One link

```
https://your-arivu-address/c/<secret key>/mcp
```

The address and the key are together. You paste it in the AI app, choose "No authentication" or "No sign-in", and it is connected.

- **One link per app.** ChatGPT gets one, Claude gets another. Turning one off does not break the others.
- **You choose what it may do:** read and write, or read only.
- **Arivu knows who saved what,** because each link has a name.
- **The link is shown once.** Arivu keeps only a fingerprint of it. Lost it? Make a new one.

**The risk to know:** anyone who gets the link can use your memory, and links are easier to leak than passwords (chats, screenshots, browser history). So each link can be turned off in one click, the site shows when it was last used, and the key is removed from Arivu's logs. Today the server writes the full path to its log, so this must be fixed before the first link exists.

## 2. Three ways in, one memory

| Way | For | When |
|---|---|---|
| **One link** | Any app with a "no sign-in" option | Build first |
| **Address + key in separate boxes** | Claude Code, Codex, Le Chat, scripts | Works today with one key. Will use the same per-app keys |
| **Sign in with a button (OAuth)** | Apps that insist on a login | Later, only if an app you use needs it |

All three reach the same 5 tools and the same database.

## 3. Which apps can connect

| App | Custom MCP | One link should work? | Source |
|---|---|---|---|
| Claude (web, desktop) | Yes, all plans. Free allows one connector | Yes, choose "No sign-in" | [Claude help](https://support.claude.com/en/articles/11175166-get-started-with-custom-connectors-using-remote-mcp) |
| ChatGPT (web) | Yes on Business, Enterprise and Edu. **Reports disagree about Free, Plus and Pro** | Yes, choose "No authentication" | [OpenAI guide](https://developers.openai.com/api/docs/guides/custom-mcp-server) |
| Le Chat (Mistral) | Yes | Yes | [Mistral docs](https://docs.mistral.ai/le-chat/knowledge-integrations/connectors/mcp-connectors) |
| Grok | Yes, all users | Probably. Its docs do not list the sign-in types | [Grok docs](https://docs.grok.com/grok/connectors) |
| Perplexity | Reported on Pro and Max | Needs a test | [Third party](https://calmara.app/mcp-compatibility) |
| Gemini app | Reported as limited | Needs a test | [Third party](https://calmara.app/mcp-compatibility) |
| Copilot (consumer) | Reported as no | No. Use the **Copy** page | [Third party](https://calmara.app/mcp-compatibility) |
| Claude Code, Codex, editors | Yes | Yes, or address + key | |

We have not tested any of these with Arivu yet. The website will only say "works" for apps we have tested.

## 4. Making the MCP flexible

| Change | Why |
|---|---|
| A public `https` address on the normal port (443) | Chatbots connect from their company's servers, not from your computer. Claude accepts only port 443 |
| Mark search, get and recent as "read only" | ChatGPT treats an unmarked tool as a write and asks for permission. None are marked today |
| Clearer tool descriptions and server instructions | Chatbots have no Arivu skills or hooks. Today's text is only "Save/update note." |
| Count request limits per link, not per internet address | Many users of one chatbot can share the same address |
| Relax the website-origin check for link connections only | Today an unknown origin is refused. The key already protects these connections |
| Survive a restart without breaking open chats | Sessions are held in memory today |
| Stay with standard MCP only, no tricks for one app | So future apps work too |

---

# Part B: The new website

## 5. The idea

**Arivu** (அறிவு) is the Tamil word for knowledge. Tamil knowledge was kept on **palm-leaf manuscripts**: long, narrow leaves held together by a thread.

That is exactly this product:

- **A memory is a leaf:** a long, narrow row that opens to read.
- **A link is the thread:** a thin line joining connected memories.
- **Copying is bundling:** the leaves you pick are tied into one bundle.

We borrow the *structure*, not the costume. No brown paper, fake texture or ancient-looking letters. It should feel modern, sharp and quick.

## 6. The look

| Part | Choice |
|---|---|
| Overall | Clean, bright surfaces and strong text. Style comes from the leaf shape, the thread and good spacing |
| Main colour | Deep palm green: main buttons and the current selection only |
| Second colour | Marigold: **only** for the thread, so links are always easy to spot |
| Letters | **Anek**, a free font family with matching English and Tamil letters |
| Dark mode | Yes, follows your device |
| Movement | Short and useful (about 0.2 seconds): a leaf opens, the thread draws when you link, picked leaves slide into the bundle. Off if your device asks for less motion |
| Removed | Thick black borders, hard shadows, yellow boxes, everything squeezed on one page |

## 7. The pages

Left menu on a computer, bottom bar on a phone. Five places only.

| Page | What you do there |
|---|---|
| **Memories** | Find, read, edit, link |
| **Add** | Paste or upload a chat |
| **Copy** | Bundle memories for an AI that is not connected |
| **Connect** | Link your AI apps |
| **Settings** | Login, backup, download everything |

`Ctrl/Cmd + K` opens a quick search from anywhere.

### Memories (home)

```
┌──────────┬────────────────────────────────┬──────────────────────────┐
│ Arivu    │ Search your memory…            │ Arivu deployment     Edit│
│          │ All · Projects · Preferences   │ Facts                    │
│ Memories │ ☐ Arivu deployment      today ─┤  Port 9000   since 20 Dec│
│ Add      │ ☑ Server passwords rule  2d    │  Port 8000   ended 20 Dec│
│ Copy     │ ☑ Website plan           3d    │ Summary · Decisions · …  │
│ Connect  │ ☐ Reading list           1w    │ Linked                   │
│ Settings │                                │  ●── Website plan        │
│          │ 2 picked        [Copy bundle]  │ History (4)              │
└──────────┴────────────────────────────────┴──────────────────────────┘
```

- Search results show the matching sentence, not just the title.
- Edit one section at a time, so the rest cannot be lost.
- Link by typing a name. No ID numbers.
- History shows what changed, with a restore button.
- Archive has an **Undo**.

### Add a chat

Three short steps: **Paste → Check → Save.**

```
Found 3 topics in this chat                  2 secrets hidden
┌───────────────────────────────────────────────────────────┐
│ Deployment moved to port 9000                             │
│ [Add to "Arivu deployment" ▾]   Link to: Website plan     │
│   Port: 8000 → 9000                                       │
└───────────────────────────────────────────────────────────┘
┌───────────────────────────────────────────────────────────┐
│ Books to read                       [New memory ▾]        │
└───────────────────────────────────────────────────────────┘
                                             [Save 3 memories]
```

Each part can be **new**, **added to** an existing memory, **new and linked**, or **skipped**. You see the change before saving.

### Copy

Your picked memories on the left and the finished text on the right. Choose **Short, Medium or Full**, see the length, press **Copy**. It warns you if something was left out to fit.

### Connect

```
Connect an AI app
[Claude] [ChatGPT] [Le Chat] [Grok] [Claude Code] [Other]

ChatGPT                                  May: (•) read and write ( ) read only
1. Copy your link          https://…/c/••••••/mcp        [Copy link]
2. Open the plugins page and choose "Add custom MCP server"
3. Paste the link and choose "No authentication"
4. Waiting for ChatGPT…  →  ✓ Connected, 5 tools found

Your connections
Claude        read and write    used 2 min ago     [Turn off]
Le Chat       read only         used 3 days ago    [Turn off]
```

- Steps are written for each app. **Other** gives general steps for any MCP app.
- Step 4 is live: the page says "Connected" by itself when the app first calls Arivu.
- It also offers a short instruction text to paste into the app, so it remembers to search and save.
- If an app cannot connect, the page says so and points to **Copy**.

### First visit

Set a password → connect one AI → "Ask it to remember something" → your first leaf appears.

Every page also gets a loading, empty, error and offline state. Empty pages explain what to do next.

## 8. How it is built

| Part | Choice | Why |
|---|---|---|
| Screens | React, TypeScript, Vite, Tailwind, **shadcn/ui** | shadcn/ui is made for this. We own the code and restyle it, so it does not look like a default shadcn site |
| Delivery | Built into plain files, packed **inside the Rust program** | Still one program. Node is needed only to build, never to run |
| Data | The existing `/ui/api`, extended | Login and safety checks stay |
| Works with | Phone and computer, keyboard only, screen readers | Target: WCAG AA |
| Size | First load under about 200 KB compressed | Target, not measured |

shadcn parts used: Sidebar, Command, Table, Sheet, Tabs, Dialog, Select, Checkbox, Badge, Toast, Skeleton, Form.

## 9. Order of work

| Step | What | Done when |
|---|---|---|
| **1. Safe memory** | Step 1 of SIMPLE_PLAN: stop edits from cutting or overwriting memories | A 5-section memory keeps every section. The new site must not sit on the old bugs |
| **2. One link** | Per-app keys, read-only option, turn off, keys hidden from logs, the flexible MCP changes | Claude and one other chatbot save and find the same memory by link. A turned-off link is refused |
| **3. Design base** | PRODUCT.md and DESIGN.md, colours, font, menu, login pages | You approve the Memories page on phone and computer before the rest is built |
| **4. Memories + Connect** | The two most important pages | You can find, edit and link a memory, and connect an app by following the page alone |
| **5. Copy + Add** | Bundles, paste, split, append, link | A chat with 3 topics is sorted correctly, and nothing is replaced without showing you |
| **6. Finish** | Impeccable critique, audit and polish. Real browser tests. Delete the old pages | Keyboard, phone, dark mode and error states all checked |

The old site stays until the new one passes step 6.

## 10. Choices I made for you

Say so if you want any of them different.

1. The palm-leaf idea, with green and marigold.
2. One link per app, instead of one link for everything.
3. One user (you). Sharing with other people would be a separate, larger job.
4. No OAuth sign-in at first.

**Needed from you before step 2:** a permanent public `https` address. A temporary tunnel address can change, and then every link breaks.
