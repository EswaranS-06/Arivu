# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

## Stack

Delegated: a server written in Blood that also serves the website. The website is plain HTML, CSS and small JavaScript modules, because it must stay light.

## Users

One person, the owner. They use many AI apps (web chatbots, coding agents and others) and want all of them to share one memory. They open the website to read, fix and explore that memory, and to connect another AI.

## Product Purpose

Arivu is one shared memory for every AI that supports MCP. An AI can read, search, create, update, append, link, merge and remove memories. It works when a fact saved through one AI is found by another, and nothing is lost on the way.

## Positioning

Every AI writes to the same linked wiki, and the owner can see which AI wrote what and undo it.

## Operating Context

- Runs on the owner's own server. Web chatbots reach it through a Cloudflare Tunnel.
- The owner opens the website from a desktop browser and from other devices.

## Capabilities and Constraints

- Website jobs: read and explore, write and edit, check AI changes, paste a chat in, copy memories out, get the connection code for each AI, check that each AI is connected, and browse a graph of linked memories.
- Links between memories are required. They are written as `[[Title]]`.
- AI changes happen at once. Old versions are kept, and removed memories stay in Trash until the owner empties it.
- Memories are removed only when asked, or after two memories are merged.
- Search combines words, links and meaning, using a small local model.
- It starts empty. Importing the old memories is a later option.
- Light weight and speed come before extra features.
- The repository is public. No real memory, key or private address may appear in it.

## Brand Commitments

- Name: Arivu.
- The website should work like Obsidian without being heavy.
- Simple, everyday English.

## Evidence on Hand

No screenshots, testimonials or usage numbers exist. Do not invent any.

## Product Principles

- Never lose a memory.
- Show who changed what.
- Connecting a new AI takes one short, copyable step.
- Leave it out if it makes Arivu heavy.

## Accessibility & Inclusion

No standard was requested. The plan assumes WCAG 2.2 AA.
