# Using Arivu

[Back to the README](../README.md)

You do not use Arivu directly. You talk to your AI app in normal words, and it uses Arivu for you. Connect an app first: [Connecting AI apps](CONNECT.md).

- [What to say](#what-to-say)
- [Make your AI use it without being asked](#make-your-ai-use-it-without-being-asked)
- [What a memory is](#what-a-memory-is)
- [Links](#links)
- [When something goes wrong: undo](#when-something-goes-wrong-undo)
- [Remove and Trash](#remove-and-trash)
- [Two AIs at the same time](#two-ais-at-the-same-time)
- [The ten tools](#the-ten-tools)
- [Limits](#limits)

## What to say

Say "Arivu" the first few times, so that the AI knows where to look.

| You want to | Say something like |
|---|---|
| Save | "Save to Arivu: our website uses the font Inter, size 16." |
| Save a whole chat | "Save what matters from this chat to Arivu." |
| Find | "What does Arivu know about our website?" |
| See the newest | "List the newest memories in Arivu." |
| Add | "Add to the website memory: the main colour is green." |
| Correct | "The font size in the website memory is wrong. Change it to 18." |
| Link | "Link the website memory to the one about our logo." |
| Join | "These two memories say the same. Merge them." |
| Remove | "Remove the memory about the old logo." |
| Undo | "Undo the last change in Arivu." |

Two ready requests come with Arivu: **Save this chat** and **Tidy pasted chats**. Apps that support MCP prompts show them in a menu. In Claude Code, type `/` and look for `arivu`.

## Make your AI use it without being asked

Put this line in the file where your AI app keeps its standing instructions. For Claude Code that is `~/.claude/CLAUDE.md`. Many others use `AGENTS.md`.

```text
Use the Arivu memory server (MCP). Search it with memory_search before you answer questions about my projects, people or earlier decisions. Save new decisions and facts that I will need again. If the search finds nothing, say so.
```

## What a memory is

A memory is one note. It has:

- a **title**, which no other memory may have at the same time. `Garden` and `garden` count as the same.
- a **text**, in Markdown: plain text where `#` makes a heading and `-` makes a list.
- a **number** (id) and a **version**. Your AI uses these. You rarely need them.

Short memories about one subject each work best. Then your AI finds the right one and does not have to read a long page.

## Links

Write the title of another memory in double square brackets to link to it:

```markdown
The garden is watered every Tuesday at 7. See [[Water bill]] and [[Garden plants]].
```

- **Links follow a new title.** If you rename `Water bill`, every memory that links to it is changed too.
- **You can link to something that does not exist yet.** Arivu keeps the link and calls it "not written yet". It starts to work when that memory is written.
- **You can show other words:** `[[Water bill|the bill]]`.
- After a **merge**, links to the old memories lead to the new one.

## When something goes wrong: undo

Arivu keeps every version of every memory, and who changed it. Ask your AI:

> Show the latest changes in Arivu.

It lists the last ten, each with a number. Then:

> Undo change 42.

An undo takes back the whole change. Undoing a merge brings back all the memories as they were. An undo is itself a change, so you can undo it too.

If the memory was changed again later, Arivu refuses, so that it does not overwrite newer text. Undo the later change first.

## Remove and Trash

"Remove" moves a memory to Trash. It is not deleted, and search no longer finds it. To get it back, undo the change that removed it.

No AI can delete anything for good. Only you can, on [the website](WEBSITE.md), in Trash.

Arivu tells your AIs to remove only when you ask, or when two memories are merged. An AI can still make a mistake. That is why Trash and undo exist.

## Backups

With the [service installed](INSTALL.md#keep-it-running), Arivu backs up every night and keeps the newest 14 days. [Backup and restore](BACKUP.md) shows how to get one back.

## Two AIs at the same time

Two apps can use Arivu at once. If both change the same memory, the second one is stopped and gets the new text, so that it can try again with both changes in mind. The only change it may make without looking first is to add text at the end, or a link.

## The ten tools

Your AI app shows these names when it asks for permission.

| Tool | What it does | Changes something? |
|---|---|---|
| `memory_search` | Finds memories by words and meaning, best first. Without words, lists the newest | No |
| `memory_read` | Reads up to ten memories, or one section | No |
| `memory_link` | Lists, adds or removes links | Only add and remove |
| `memory_create` | Saves a new memory | Yes |
| `memory_alter` | Changes one piece of text, or one section | Yes |
| `memory_update` | Replaces the title, the whole text, or both | Yes |
| `memory_append` | Adds text at the end, or at the end of a section | Yes |
| `memory_merge` | Joins memories into one. The others go to Trash | Yes |
| `memory_remove` | Moves a memory to Trash | Yes |
| `memory_undo` | Lists the latest changes, or takes one back | Only when it takes one back |

It is fine to always allow the first two. An app with a `--read-only` key sees only the first three, and only the "list" part of `memory_link`.

## Limits

| | Limit |
|---|---|
| One memory | 1 MB of text, and links to 1,000 different titles |
| Title | 200 characters, without `[ ] \| #` or a backtick |
| Calls | 300 a minute for each key |
| Search | Finds words and their English forms (`filter`, `filtered`). With the [model file](INSTALL.md#search-by-meaning) it also finds by meaning, in English. Tamil is found by its words only, written as in the memory. Only the first 16 different words of a question count |
