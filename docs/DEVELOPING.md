# For developers

[Back to the README](../README.md)

Arivu is one program written in [Blood](https://github.com/anomalyco/blood) 0.0.30, with one SQLite file. There is no Node, no Python and no separate database when it runs.

## Read first

- [Build plan](PLAN.md): what we build, the rules for memories, and the stages.
- [Status](STATUS.md): what is done, how it behaves, known limits, and a list of traps in Blood that cost us time.

Blood is newer than most AI models and most tutorials. Do not write it from memory. Its own guide is in `~/.local/share/arivu-blood/toolchain/share/skill/SKILL.md`, with more in `share/guide/` beside it.

## Folders

| Folder | What is in it |
|---|---|
| `app/` | Start-up, settings, the web server, the `key` commands and the `stdio` bridge |
| `auth/` | Makes keys and their fingerprints |
| `core/` | Memories, versions, links, merge, Trash, undo and the database. No web code |
| `mcp_tools/` | The ten tools that AIs call, their descriptions and their error messages |
| `search/` | The small language model for search by meaning |
| `tools/` | Makes the model file. Backup, restore, and installing the service |
| `tests/` | Whole-program tests and made-up test memories |
| `spikes/` | Stop tests: they kill the program while it saves, and check that nothing is lost |
| `docs/` | These guides, the plan, and the drawing of the coming website |
| `state/` | Your own memories. Made on the first start. Never goes to git |

## What happens when an AI calls a tool

1. `app/server.blood` gets a request at `/mcp`. It checks the key before it reads the rest.
2. Blood's MCP package reads the message and finds the tool's name.
3. `mcp_tools/tools.blood` checks the arguments and the permission of the key.
4. `core/` does the work in one database step: it saves the memory, its new version and its links together, or nothing at all.
5. The answer goes back. The text of a memory is always in a separate block, marked as stored data, so that an AI does not take it for an order.

One request is handled at a time.

## Change something

1. Change the code.
2. Run all checks. They need `python3`, and take a few minutes the first time:

   ```bash
   ./check.sh
   ```

   This runs the compiler's check, the style check, all Blood tests, the check of the test data, tests of the real program through MCP and the website, and the search quality check on the sample memories, and a backup and restore. Without the model file the quality check says `SKIPPED`, which is fine. `python3 -I tests/quality/run_quality.py BINARY --speed` also times 5,000 memories, and `python3 -I tests/perf/run_perf.py BINARY [--large]` measures the targets of the plan.

3. Try it beside your real Arivu, with its own port and its own empty folder:

   ```bash
   ARIVU_BIND=127.0.0.1:9021 ARIVU_STATE=/tmp/arivu-try ./run.sh
   ```

To run the tests of one folder, put Blood on your path first:

```bash
export PATH="$HOME/.local/share/arivu-blood/bin:$PATH"
blood test core
```

One build uses about 1.5 GB of memory. On a small computer, run one at a time.

## After changing how memories are saved

Run the stop test too. It kills the program again and again while it saves, and then checks the file with normal SQLite:

```bash
export PATH="$HOME/.local/share/arivu-blood/bin:$PATH"
mkdir -p build
blood build core_crash.main --release -o build/core_crash
python3 -I spikes/core_crash/run_crash.py build/core_crash state/crash-test
rm -r state/crash-test
```

The last line must say `PASSED`.

## Rules

- This repository is public. Never commit keys, real memories, private addresses, or anything from `state/`.
- Every change to a memory goes through `core/state.blood`. Do not write to the tables from anywhere else.
- To change the tables, add a new step to `migrations()` in `core/store.blood`. Never edit an old step.
- Never write a memory's title or text to the log.
- Each rule has a test that fails if the rule is broken. Keep it so.
