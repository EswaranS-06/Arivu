# Status

Last updated: 1 January 2027

**Now:** stages 0, 1 and 2 are done. On 1 January 2027 a memory saved with Claude Code's key was found by the real Antigravity CLI over the private network.
**Next:** wait for the owner's yes, then stage 3 (Search and links).

**Address:** port 9010. The owner asked for 9000, but another app on the server uses it. Test over the private Tailscale network first. Cloudflare Tunnel comes later, in stage 5.

**Guides for users:** `README.md`, and `docs/INSTALL.md`, `CONNECT.md`, `USING.md`, `BACKUP.md`, `TROUBLESHOOTING.md`, `DEVELOPING.md`. Their commands were followed from an empty Debian 13 machine on 1 January 2027. Update them when a command, message or stage changes, and change the branch name in the README when `arivu-new` becomes `main`.

## Stages

- [x] 0 Prove the risky parts
- [x] 1 Memory core (built and reviewed; waiting for the owner)
- [x] 2 First AI connected
- [ ] 3 Search and links
- [ ] 4 Website
- [ ] 5 Web chatbots
- [ ] 6 Finish

## Stage 1: memory core

**Result (1 January 2027):** `./check.sh` passes with no lint findings. Rule tests are in `core/rules_tests.blood` (names start with `r1`..`r10`); random operations and random text are in `core/property_tests.blood`; file, schema and locking checks in `core/store_tests.blood`; one test per review finding in `core/review_tests.blood`.

- Sudden stops: 60 `kill -9` rounds on the real disk, 13,605 confirmed changes, 0 damaged, 0 missing, 0 half-done. Not a power cut test.
- Disk errors: `python3 -I spikes/core_crash/run_limit.py BIN state/core-limit` caps the file size, then lifts the cap. The same `Store` recovers, and no save reported as failed was stored.
- Run the stop test again: `blood build core_crash.main --release -o BIN`, then `python3 -I spikes/core_crash/run_crash.py BIN state/core-crash`.
- Speed (release, real disk, 680-byte memories): create 0.6 ms at 1,000 and at 5,000 memories; update 0.7 ms at 1,000, 0.8 ms at 5,000; a rename that rewrites every memory 0.13 s at 1,000, 0.66 s at 5,000. Timings: `BIN bench state/core-bench 5000`, then delete the folder.
- Uses `bsqlite` directly, not the `sql` package: we set `synchronous=FULL`, the hash key, the clock and the seed ourselves, and need no second layer.

### API (package `core`)

`let s = core.open(state_dir)?` then `defer core.close(move s)`. One `Store` per task. All calls need `{ Fs, Clock, Random }` and fail with `core.Error`. Log only `e.code()`: `Error` and memory structs have no `Show` on purpose.

- Types: `Actor` (`.Owner`, `.Connection { id, name }`), `Ref { id, version }`, `Written { id, version, change }`, `Page { offset, limit }` (limit 1..200).
- Write (first argument is the actor): `create(title, text)`, `update(ref, Option title, Option text)`, `rename(ref, title)`, `alter(ref, old, new)`, `alter_section(ref, heading, body)`, `append(id, Option version, added, section?)`, `link_add(id, Option version, title)`, `link_remove(ref, title)`, `merge(target, sources, title, text)` -> `Merged { written, links_missing }`, `remove(ref)`, `restore(id, title?)`, `purge(id)` -> change id, `empty_trash()` -> `Emptied`, `undo(change)` -> `Undone { change, memories }`.
- Read: `read(id)` (also Trash), `find(title)`, `read_section(id, heading)`, `list(page)`, `list_trash(page)`, `links_of(id)` -> `out`, `incoming`, `not_written`, `history(id, page)`, `read_version(id, number)`, `changes(page)`.

### How it behaves

- `version` holds every state, the current one too. A new index for stage 3 goes in `reindex` (`core/state.blood`); also remove it in `delete_for_good` (`core/trash.blood`).
- A schema change is a new entry in `migrations()` (`core/store.blood`); then update the table count in `prepare_connection`.
- A change that was undone does not count as a later change, so changes can be undone one by one, newest first.
- `link_add` may omit the version (it only adds); `link_remove` may not.
- Related means the last `Related` heading whose section reaches the end of the text.
- New errors: `nothing_to_change` (a call with no effect writes nothing), `section_broken` (the new section text would swallow or cut short a section), `linker_too_large` (carries id and title), `rewrite_failed`.
- A rename or merge may push a linking memory 64 KiB past 1 MB. Such a memory can be read, removed, restored, undone and shrunk, not grown.
- Titles also refuse a backtick, a final backslash and invisible characters (U+200C and U+200D are allowed).
- One memory can link to at most 1,000 different titles (`too_many_links`). Undo and restore always work, and a memory already over the limit may be changed if it gains no target.
- `links_of(id, from, limit)` returns one page of each of the three lists, with their totals.
- Opening a file with the current schema takes no write lock. `core.open` waits 1 s for a lock, `core.open_waiting(state, ms)` as long as given. `tests/core/open_race.py` checks three processes opening one file at once.
- `bsqlite` automatic checkpoints are off: a failed one made a saved change look failed. `Store.heal` checkpoints between calls once the log passes 4 MB.
- `purge` works only on a memory in Trash. A change that touched a purged memory cannot be undone.

### Known limits

- Titles compare by simple case folding only (`ß` and `ss` differ; composed and decomposed accents differ).
- Markdown: indented code blocks are not skipped, and HTML comments are read as text.
- Rename does not rewrite memories in Trash, so a restored one may show its link as "not written yet".
- Undo of a rename does not touch memories written after it that use the new title.
- Text keeps filling history: every version stores the whole text. Deleted bytes may stay in the file (`bsqlite` has no `secure_delete`).
- Not tested: power cut, and a failing disk sync during COMMIT (the caller may then see an error for a change that is there).
- If the state folder is deleted while Arivu runs, this is not detected and later saves can be lost.
- Text appended to a memory with an unclosed code fence lands inside the code, so its links are not read.
- Undoing an older undo can bring back the redone text, if later undos have left the memory as that older undo left it.
- A new state folder gets mode 0700; an existing one is left as it is.
- A file that other users can read is refused (`not_private`), not repaired.

### Blood traps found in stage 1

- `from` is a keyword. `is` does not take a tuple pattern after `try`; bind the result first.
- A view of a `str` slice cannot leave the function; `.clone()` it. `str.trim()` is not Unicode aware.
- `std.SecureMap.new()` needs `Random` and fails with `IoError`.
- `bsqlite` does not use a partial index for lookups: add a plain index too (without it, create slowed as memories grew).
- `bsqlite` lacks `PRAGMA secure_delete`; partial unique indexes, triggers with `RAISE` and `user_version` work.
- `.clone()` of a slice view stays a view; `push` it into a new `str` to own it.
- `bsqlite` returns an error from COMMIT when the automatic checkpoint fails after the commit is durable.
- `blood test` stops a case after 30 s.
- Tests can inject a failure with a temporary `CREATE TRIGGER`.

## Stage 2: AI connections and the ten tools (done)

`./check.sh` passes: Blood tests, then `tests/mcp/run_mcp.py` against a release build (`--numbers` prints timings).

### Commands

`./run.sh [serve]`, `./run.sh key add NAME [--read-only]` (key once, on stdout), `key list`, `key off ID`, `stdio`, `help`. Key commands work while the server runs, and `key off` takes effect on the next request.

`stdio` reads `ARIVU_URL` (default `http://127.0.0.1:9010/mcp`) and `ARIVU_KEY`, and never opens the database.

### Code

`auth/` keys; `core/connection.blood` storage (schema step 2); `core/search_scan.blood` temporary search, which stage 3 replaces; `mcp_tools/` the ten tools and two prompts; `app/server.blood` HTTP, `app/stdio.blood` bridge, `app/cli.blood` commands.

### How it behaves

- `/mcp` takes `Authorization: Bearer KEY`, checked before the body is read. Missing, wrong or off: the same 401. Any `Origin`: 403. GET and DELETE: 405. Body limit 8 MiB. 300 calls a minute for each connection, then 429.
- No state between requests: each one opens the client's session again and drops it, so a restart breaks nothing.
- One thread. A whole request must arrive within 15 s, with or without a key (the `http` package has one time limit for all connections). At most 1,000 connections; further ones are closed at once. Every answer closes its connection.
- Refusals are JSON-RPC errors with `id: null`, code -32001. `stdio` sends them again under the waiting request's id.
- `stdio` never resends. "cannot reach" means nothing was sent; "no reply" means the change may have been saved.
- Key commands wait up to 15 s for the server to finish writing.
- Search reads one memory at a time, so there is no limit on total text. `memory_search` says when more memories match than it shows.
- `memory_link` list takes `from` to show links past the first 50; `memory_read` reads a repeated id once.
- Read-only keys see `memory_search`, `memory_read` and `memory_link` (list only), and no prompts.
- `memory_read` caps text at about 100 KB and says how to get the rest with `from`.
- `key add` stores only the SHA-256 of the key (`std.crypto.sha256`, so no native download for `crypto.awslc`).
- Measured (release): search at 5,000 memories 16 ms at worst; create over HTTP 0.5 ms; server memory 11 MB at rest, 59 MB at its highest in the test; `tools/list` reply 3,127 bytes (read only 893). At 1,000 links and 800 KB a memory, a merge of 20 takes 0.7 s. A rename rewriting 144 MB takes 2.8 s, and its undo 7.3 s.
- Official MCP libraries (JavaScript 1.32.3 and client 2.6.0, Python 1.30.0 and 2.4.1) pass with all ten tools, over HTTP and `stdio`.

### Known limits

- Search is a simple scan: words must appear as written (no stemming or meaning).
- Someone without a key who can reach the port can keep all 1,000 connections full by opening about 70 a second; everyone else is refused while they do. Look at this again before stage 5.
- A request that takes more than 15 s to upload is refused.
- The 1,000 connections need a process limit of at least 1,024 open files.
- A rename or merge holds every rewritten text in memory until it commits.
- The rate limit allows a burst of 300, then refills at 300 a minute; it resets on restart.
- `stdio` speaks `http` only and handles one message at a time.
- Real AI apps so far: Claude Code connects, Antigravity CLI connects and searches, and `mcp-remote` 0.21.4 (for Claude Desktop) works. Not tested: a save made from inside the Claude Code app, a client that never reads its reply for longer than the 30 s write limit.

### Blood traps found in stage 2

- `try` wraps only one failure type: `let x: Option<T> = try call()` drops several.
- A `match` arm `_` in a `catch` is a lint warning (`silent_catch`): name the errors.
- `[str]` has no `contains`; `Vec<str>` does. `std.text.decode_char` gives `.c`.
- A linear value cannot be matched inline from `try`: bind the `Result` first.
- `mcp.http` keeps sessions in memory; there is no stateless switch.
- `http.Config` applies to every connection alike. `OPTIONS *` is answered without `check_head` and keeps the connection unless `max_requests` is set.
- `http.ClientFetch` opens a new connection for every request; `RequestError.Connect` and `Dns` mean nothing was sent.
- `bsqlite` refuses a result larger than 128 MiB: never select many whole texts at once.
- Two SQLite connections can block each other inside the busy handler: use a short busy timeout and retry.
- `std.sys.IoKind` calls "already exists" `.Exists`.
- Blood's build cache (`~/.cache/blood/v1`) grows by gigabytes when sources are copied to other folders. It can be deleted. One build uses about 1.5 GB of memory, so run one at a time on this server.
- An HTTP `204` reply has no `Content-Length`, so a raw test client must not wait for one.

## Stage 0 tasks

Do them in this order. Tasks 3 and 4 can run together.

### 1. Skeleton (Sonnet)

- Install Blood 0.0.30 as described below, and lock that version in the project.
- Create the folders from section 3 of the plan, only as they are needed.
- Add one command that runs every check. Add a health page at `/healthz` on port 9010. The address comes from `ARIVU_BIND`, default `127.0.0.1:9010`, so the server can also listen on the private network address.
- New Arivu keeps its data in `state/` (set by `ARIVU_STATE`). `data/` and `.env` belong to the old Arivu: never read or write them.
- **Done when:** the check command passes and the health page answers.

### 2. Sudden-stop test (Sonnet) - done, passed

Result (1 January 2027): 200 `kill -9` stops, 0 damaged files, 0 missing saves, 0 half-done saves; 11,537 confirmed saves in one 197 MB file. Stops landed: 144 inside a save, 12 in COMMIT, 21 in a checkpoint, 23 while opening or re-reading. Two writers and full disk: no damage. Verdict: use `bsqlite`, with the rules in "Known facts". **Not tested: a power cut or system crash** (the test files were also in `/tmp`, which is memory). Run again with `python3 spikes/crash/run_crash.py FOLDER --seed 20270101` (FOLDER is wiped).


- Write a small program that saves numbered rows with `bsqlite` in WAL mode, and prints each number only after its save is confirmed.
- Kill it at random moments 200 times with `kill -9`. After each stop, open the file with normal SQLite, run `pragma integrity_check`, and check that every printed number is there.
- Use a temporary folder, never `data/`.
- This tests a stopped program, not a power cut. Say so in the result.
- **Done when:** 200 stops, 0 damaged files, 0 missing numbers. If not, stop and report. The fallback is normal SQLite called from Blood.

### 3. Model (Sonnet) - done, passed

Result (1 January 2027): word-piece ids match Python on every text (162 golden texts, 20,000 random texts, and one text per Unicode character); worst closeness 0.99999917 on the golden texts. The one-byte table against the 256-number float table: worst 0.999932, mean 0.999982. File: 17,670,577 bytes. Release build, file already in the disk cache: load 7 ms, 19 MB memory after load, 49 µs for a memory-sized text (676 bytes), top 10 of 10,000 vectors in 0.34 ms (`i8`) or 2.5 ms (`f32`).

- Build the file (needs Python with `model2vec`): `python3 tools/shrink_model.py`. It writes `state/model/arivu-embed-v1.bin`; the model revision and hashes are pinned in the script.
- Code: `search/` (`load`, `Model.embed`, `quantize`, `cosine`, `top_k_i8`, `top_k_f32`).
- New golden results: `python3 tests/model/make_golden.py`. Timings: `blood run --release modelbench.main`.
- Without the model file the golden test passes after printing `SKIPPED`, which shows only with `blood test --show-output`.


- Source: `minishlab/potion-retrieval-32M` on Hugging Face, MIT licence, a table of 63,091 words by 512 numbers.
- A Python script in `tools/` keeps the first 256 numbers of each word and stores each as one byte, with one scale per word. Result: about 16 MB.
- Blood splits text into word pieces as `tokenizer.json` describes, averages their rows, and scales the result to length 1.
- Keep model files out of git.
- **Done when:** for 100 made-up texts, the word pieces match Python exactly and the closeness between the two results is at least 0.999.

### 4. Test data (Haiku) - done

- 200 made-up memories with `[[links]]`, and 50 questions with the right answer for each. Include a few in Tamil.
- Never copy from `data/`.
- **Done when:** every answer names a real test memory, and every link is either valid or listed as "not written yet".

## Blood setup

- Already installed in `~/.local/share/arivu-blood`. Put `~/.local/share/arivu-blood/bin` first on `PATH`; it holds `blood`, `clang` and `clang++`.
- On another machine, use the release page of `github.com/anomalyco/blood`, tag `v0.0.30`, and check `SHA256SUMS.txt`.
- Skill guide: `toolchain/share/skill/SKILL.md`, with `references/` and `examples/` beside it. Language guide: `toolchain/share/guide/`.
- Package source at the same version is in `source/`. Read the package's own folder: `pkg/mcp`, `pkg/mcp/http`, `pkg/http`, `pkg/bsqlite`, `pkg/sql`, `pkg/md`, `pkg/crypto/awslc`.

## Known facts that save time

- `bsqlite` word search (FTS5 with `bm25`) works, and normal SQLite reads the file.
- `bsqlite` has a stopped clock until `set_clock_wall_ns` is called, and it does not support `WITH RECURSIVE`.
- Blood's MCP package covers versions 2025-06-18, 2025-11-25 and 2026-07-28. Its OAuth package is only for the app side, so we write the server side.
- Use `crypto.awslc` for passwords and fingerprints. Blood's own encryption is not audited.
- ChatGPT needs OAuth and cannot send a plain key. Claude web accepts OAuth or a key.
- The checks in Blood's MCP web package take about 70 seconds the first time.
- In the mockup, section headings skip a level. Use `h2` under `h1` in the real pages.
- `./check.sh` runs check, lint and tests. Blood 0.0.30 has no formatter.
- `workspace.blood` holds the version lock and `Grant`s. Only its members are read, so add each new code folder there. A direct `Dep` must not also have a `Grant`. `blood pkg add NAME --dry-run` prints both; then run `blood pkg lock`.
- `blood guide` refuses to run on this install (folder permissions). Read the files in `toolchain/share/guide/` directly.
- `http.serve` listens on 127.0.0.1 only. For another address and a clean stop, use `http.listen_on` with `http.serve_on_signals` (see `app/main.blood`).
- A runtime trap (bad index, overflow) in a request handler kills the whole server. Use the calls that return errors. The server runs on one thread, so a slow handler blocks everyone.
- Test routes without sockets with `http.call`; the reply body is `.Text(text)`.
- `.to_u64()` on a `u64` is a compile error. A `const` string needs `.clone()` where an owned `str` is wanted.
- `bsqlite.Database.open_rw` on Linux starts with `synchronous=FULL`; still set `PRAGMA synchronous = FULL` and `journal_mode = WAL` ourselves. Do not use `sql.sqlite`'s `Open`: it sets `synchronous=NORMAL`, which can lose recent saves in a power cut.
- With two writers `bsqlite` returns `database is locked` often, also from checkpoints. Use `BEGIN IMMEDIATE`, `set_busy_timeout`, and `ROLLBACK` then retry. Keep one writer in the server.
- A full disk gives `Error.Full`; a file size limit (`ulimit -f`) gives `Error.Io` or kills the program. The file stayed sound. Carrying on with the same connection after such an error was not tested: close and reopen.
- `bsqlite.Database` is a linear value: add `defer bsqlite.Database.close(move db)` right after opening it.
- `.gitignore` has `token*`, so a file such as `tokenize.blood` is silently left out of git. Check new files with `git status`.
- model2vec reads only the first 3,584 characters, keeps the first 512 word pieces **including unknown ones**, and then drops the unknown ones. `[SEP]`, `[CLS]`, `[PAD]` and `[MASK]` typed in a text count as special pieces.
- `blood lint` warnings fail `./check.sh` before any test runs.
- A passing test's output is hidden. Tests run from the repository root.
- A direct `Dep` on a workspace package needs its `caps` written out: `Dep { name: "search", caps: [.Fs] }`.
