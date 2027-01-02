# AIs that use the memory by themselves

Goal: every AI reads Arivu at the start of a chat and saves what it learned before it replies, without being asked.

Three things make that happen:
1. A short **instruction prompt** the owner pastes into each app. Different per app, inside that app's length limit. It says: read the "Start here" memory first, and save before replying.
2. The **Start here** memory: the full rules for using Arivu. Arivu creates it once; the owner can edit it.
3. The MCP `instructions` text and tool descriptions say the same, for apps with no prompt.

## Shared data: `web/site/guides.js`

```js
export const GUIDES = [{
  id: 'claude-web',          // also: chatgpt-web, gemini-web, grok-web, claude-code, claude-desktop, codex, opencode, antigravity, other
  name: 'Claude',            // tab label
  hosts: ['claude.ai'],      // sign-in return hosts that select this tab; [] otherwise
  limit: 1500,               // characters the prompt's box accepts, or null if no limit is published
  limitSource: 'https://…',  // official page, or '' if not confirmed
  where: 'Settings > …',     // where the prompt goes
  connect: ['step', …],      // how to add Arivu in this app (plain text; {URL} is replaced by the /mcp address, {KEY} by a key)
  install: ['step', …],      // how to paste the prompt
  prompt: '…',               // within limit
  notes: ['…'],              // e.g. allow write tools without asking, plan needed, not supported
}];
```

Plain text only (the pages never use innerHTML). Also `web/site/start-here.md`: the text of the "Start here" memory.

## Where it shows
- **Connected AIs** (`#/ais`): a tab per app with the steps, the prompt and a Copy button.
- **After the password on the permission page** (an app signing in): instead of returning at once, a standalone page with the same tabs (the app's tab preselected) and a **Continue** button that returns to the app. The sign-in code is made when Continue is pressed, so reading slowly does not make it expire.
