# Arivu

A light, fast memory server for every AI that supports MCP, plus a website for the owner. Written in Blood.

## Read first

1. `docs/STATUS.md`: where we are and the next task. Update it after every task.
2. `docs/PLAN.md`: read only the section for the current stage.
3. `docs/design/mockup.html`: the look. Open it only for website work.

## Rules

- Simple English and short answers for the owner.
- This repository is public. Never commit `data/`, `.env`, keys, real memories or private addresses.
- Never delete `data/`, `target/` or the old server on port 8010 without asking. They hold the owner's old memories.
- Blood stays at version 0.0.30. Do not write Blood from memory: read its skill guide and a working example first (see `docs/STATUS.md`).
- Sonnet writes Blood code, database, search, login and map. Haiku writes pages, simple tests, test data and documents.
- One task at a time per file. Run agents in parallel when their files are separate; never two on the same file.
- A task is done only when its check passes. After two failures on the same check, stop and report.
- Finish a stage, tell the owner what they can try, and wait for a yes before the next stage.
- Website look: professional, minimal, elegant, like the mockup. No themes or decoration.
- Anything outside section 1 of the plan needs the owner's yes.
