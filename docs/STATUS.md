# Status

Last updated: 2 January 2027

**AIs that use the memory by themselves (`docs/GUIDES.md`) and Docker (2 January 2027):** built; `./check.sh` passes. The "Start here" memory is made once at start; setup guides are on Connected AIs and on the permission page before Continue; `tools/docker-build.sh` makes a 32 MB image. Not tried: real web chatbots, arm64, `docker compose up` itself. Any AI that may change memories can also change "Start here", which the others follow.

**Now:** stages 0 to 6 are built (now on `main`) and `./check.sh` passes. The server runs as the user service `arivu` with a nightly backup. Not tried: a real AI provider key, real ChatGPT or Claude web, a Cloudflare Tunnel, a reboot.
**Next (owner):** add the Gemini key under Settings and press Test; try the website on a phone; choose a public address and follow `docs/TUNNEL.md` if web chatbots are wanted.

**Address:** port 9010. The owner asked for 9000, but another app on the server uses it. Test over the private Tailscale network first. Cloudflare Tunnel comes later, in stage 5.

**Guides for users:** `README.md`, and `docs/INSTALL.md`, `CONNECT.md`, `USING.md`, `BACKUP.md`, `TROUBLESHOOTING.md`, `DEVELOPING.md`. Their commands were followed from an empty Debian 13 machine on 1 January 2027. Update them when a command, message or stage changes.

## Stages

- [x] 0 Prove the risky parts
- [x] 1 Memory core (built and reviewed; waiting for the owner)
- [x] 2 First AI connected
- [x] 3 Search and links (built; waiting for the owner)
- [ ] 4 Website
- [ ] 5 Web chatbots (built; waiting for a public address and the real apps)
- [ ] 6 Finish (built and measured; service installed on 2 January 2027; waiting for the owner)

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

- `version` holds every state, the current one too. The search index is kept by `reindex` (`core/state.blood`) and `delete_for_good` (`core/trash.blood`).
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

`auth/` keys; `core/connection.blood` storage (schema step 2); `mcp_tools/` the ten tools and two prompts; `app/server.blood` HTTP, `app/stdio.blood` bridge, `app/cli.blood` commands.

### How it behaves

- `/mcp` takes `Authorization: Bearer KEY`, checked before the body is read. Missing, wrong or off: the same 401. Any `Origin`: 403. GET and DELETE: 405. Body limit 8 MiB. 300 calls a minute for each connection, then 429.
- No state between requests: each one opens the client's session again and drops it, so a restart breaks nothing.
- One thread. A whole request must arrive within 15 s, with or without a key (the `http` package has one time limit for all connections). At most 1,000 connections; further ones are closed at once. Every answer closes its connection.
- Refusals are JSON-RPC errors with `id: null`, code -32001. `stdio` sends them again under the waiting request's id.
- `stdio` never resends. "cannot reach" means nothing was sent; "no reply" means the change may have been saved.
- Key commands wait up to 15 s for the server to finish writing.
- `memory_search` says when more memories match than it shows. How it searches: see stage 3.
- `memory_link` list takes `from` to show links past the first 50; `memory_read` reads a repeated id once.
- Read-only keys see `memory_search`, `memory_read` and `memory_link` (list only), and no prompts.
- `memory_read` caps text at about 100 KB and says how to get the rest with `from`.
- `key add` stores only the SHA-256 of the key (`std.crypto.sha256`, so no native download for `crypto.awslc`).
- Measured (release): search at 5,000 memories 16 ms at worst; create over HTTP 0.5 ms; server memory 11 MB at rest, 59 MB at its highest in the test; `tools/list` reply 3,127 bytes (read only 893). At 1,000 links and 800 KB a memory, a merge of 20 takes 0.7 s. A rename rewriting 144 MB takes 2.8 s, and its undo 7.3 s.
- Official MCP libraries (JavaScript 1.32.3 and client 2.6.0, Python 1.30.0 and 2.4.1) pass with all ten tools, over HTTP and `stdio`.

### Known limits

- Someone without a key who can reach the port can keep all 1,000 connections full by opening about 70 a second; everyone else is refused while they do. Looked at again in stage 5: the `http` package has one time limit for all connections and no way to drop the oldest idle one, so it is unchanged. Through a Cloudflare Tunnel a stranger talks to Cloudflare, not to this port; how much that protects is not tested.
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

## Stage 3: search and links

`./check.sh` passes: 159 Blood tests, the MCP and web end-to-end tests, and `tests/quality/run_quality.py` (`--speed` times 5,000 memories, `--old BINARY` compares save time, `--misses` lists what was not found).

### Code

`core/words.blood` splitting and folding; `core/passage.blood` passages; `core/index.blood` index and vectors; `core/find.blood` search; `core/suggest.blood` suggestions; `search/` the model.

### How it behaves

- Schema step 4: `passage` (memory, version, byte range, 256-byte vector), `passage_words` (FTS5, contentless), `pending` (passages waiting for a vector). A memory in Trash has no passages. Every text change updates them in the same transaction.
- A passage is about 500 to 1,200 bytes, cut at blank lines and headings.
- Words are split by Arivu, not by FTS5, so Tamil vowel signs stay in their word. A word with any character past the Latin letters is indexed as `9q` plus seven digits for each character. Queries are quoted words only, so no query is read as FTS5 syntax.
- English forms match (porter). In a query of up to 3 words, a word may be the start of one. Common English words are left out of queries; the first 16 different other words count.
- `bsqlite` has no `OR`, `rank` or column filters in `MATCH`: each word is asked for alone and the BM25 scores are added.
- A search scores about 40,000 matching passages over all its words: rare words everywhere, common ones only in the newest passages (judged from the last 2,000). Past 1,000,000 words × passages it asks for fewer words (at least 6, the longest).
- Parts of words: when fewer memories match by words than asked for, memories holding every typed piece inside the title or text are added after the word matches (this finds `organizat`, digits in a number, emoji, `₹`). All titles are read, and 16 MiB of text, newest first.
- Vectors are read 20,000 passages at a time, and only the 150,000 newest are held. If they cannot be read, search goes by words.
- Ranking: exact title first; then reciprocal rank fusion (k = 20, equal weights) of BM25 and cosine (at least 0.25); then, if there is room, neighbours linked with the first 3 hits, marked `(linked with id N)`.
- `memory_search` takes `max_chars` (200 to 20,000): the size of the results. Default reply as before: 8 results, 160-character passages.
- Model: `ARIVU_MODEL`, default `<state>/model/arivu-embed-v1.bin`. Missing or damaged: one log line, words only. A different model file: all vectors are made again at start, 200 passages a step.
- Text that is mostly not in Latin letters gets no vector: the model is English, and unrelated Tamil notes came out 0.9 alike.
- Suggestions: a title named as whole words (titles of one word need 4 bytes and must not be a common word; the first 64 KiB of a text are looked at; a title is looked up by its first 12 words, and at most 200 longer ones are checked for a text), or cosine of the memory means at least 0.60. `memory_link` list shows up to 5. `memory_create` warns at 0.80 (on the samples, all 4 pairs above it were real near-duplicates) and never changes anything.
- The map (`/api/graph?suggested=1`) looks from the 300 most recently changed memories only (names in their first 8 KiB), at most 2 pairs for each memory.
- On open, memories whose passages do not match their version are indexed again. This covers old files, and changes an older server made after a newer program upgraded the file.

### Measured (release, this server)

- The 50 questions, right memory in the top 5: words only 48 (96%); words and meaning 50 (100%). Word and exact-title questions 20 of 20 both ways. Tamil 5 of 5, by words.
- 5,000 sample-sized memories: search median 5 ms, worst 19 ms; first search after a save 15 ms; related 9 ms; graph 14 ms, with suggestions 107 ms; memory 35 MB at rest, 81 MB at its highest.
- Indexing an earlier version's file of 5,000 memories: 1.6 s (once). Making 5,000 vectors: 0.35 s. Start when indexed: 0.04 s.
- Save at 5,000: median 0.9 ms (before: 0.6 ms), worst 33 ms. A 1 MB memory: 0.2 s to save (before: 15 ms). A rename rewriting 3,000 memories: 0.9 s, its undo 1.0 s.
- 5,000 memories of about 3 KB (24,000 passages): search median 24 ms, worst 59 ms; graph with suggestions 185 ms; 74 MB.
- Large files, 16 common words: 250 ms at 62,000 passages, 270 ms at 182,000, 410 ms at 300,000. Memory at its highest: 96, 149 and 166 MB. First search after a change: 225, 450 and 525 ms.
- 5,000 titles starting alike and 300 texts repeating that word: graph with suggestions 140 ms.

### Known limits

- No stemming or meaning for Tamil: a word with an ending (`குக்கரில்`) does not find the bare word (`குக்கர்`) unless the query is short and the bare word is what is typed.
- Search and memory use grow with the number of passages, not memories. Past about 25,000 passages a common word can take over 50 ms, past about 200,000 a long query over 300 ms and memory over 150 MB.
- On large files a common word can miss an older memory that no rarer word, part of a word or meaning finds.
- Parts of words are only looked for when few memories match whole words, and in older text only within the 16 MiB.
- Every vector is read again at the first search after any change.
- Suggestions and the similar warning compare the mean of a memory's passages, so one shared part of two long memories is not noticed.
- The index doubles some of the text on disk, and `bsqlite` writes it: a normal SQLite needs 3.43 or newer to read the file.
- After a newer Arivu has opened a memory file (server or `arivu password`), restart the running server. An older program cannot open the file again.
- Not tried: a browser showing the new routes, a real AI app with the new tools, `shrink_model.py` from the steps in `INSTALL.md` on a fresh machine.

## AI provider (branch `arivu-api`, 2 January 2027)

Server side of "AI provider" in `docs/WEB.md`; `./check.sh` passes. It replaces the model machine, `.env` and `tools/model/` of branch `arivu-new`. The pages are website work and are not covered here.

### Code

`web/ai.blood` services, settings, `state/ai.json`; `web/providers.blood` requests and replies (the doc pages used are named at its top); `web/jobs.blood` the three jobs; `web/organize.blood` "Make memories"; `app/model_call.blood` `arivu model-call REQUEST ANSWER`, the only code that uses https.

### How it behaves

- The server starts `/proc/$PPID/exe model-call` through `/bin/sh` in the background (660 s at most). Only paths are on the command line. The request file holds the key: 0600 in `state/jobs/` (0700), removed as soon as it is read.
- TLS is `tls.awslc` (AWS-LC), with `allow_ffi: true` on that one dependency of `app`. The first build fetches or links its native library.
- Every website request takes in a finished job and removes job files that belong to no running one; a call left over from before a restart removes its own. If no request ever comes, a finished answer stays in `state/jobs/` until the next one or a restart.
- One job at a time. The latest result of each kind is held in memory only. After a restart an interrupted job is reported as failed; its call is not stopped and ends by itself.
- Output allowance: Compact words × 3 + 4,096, Make memories 16,000, test 2,048 (a thinking model uses part of it for thoughts).
- `custom` and `nvidia` get `max_tokens`; `openai` gets `max_completion_tokens`.
- Related titles for "Make memories": up to 12 searches over parts of the chat, 60 titles at most.

### Not tried

- No real key: each named service was called once with an invalid key (TLS and the message worked). A real answer from any of them is untried, so the default model names are from their documents only.
- A custom `https` service with a good certificate and a private address.

### Known limits

- A `custom` address with a host name over `http` is refused, even on a private network: use the IP address.
- The server makes no size check of the model's own limits: a small custom model may refuse or cut a long text.

### Blood traps found

- `std.sys.Process.run` waits for the child. To start something and go on, run `/bin/sh -c '( ... ) >/dev/null 2>&1 &'`.
- A child of the server inherits its blocked stop signals (`std.sys.Signals.open`); `env --default-signal` restores them.
- A C-backed layer such as `tls.awslc` can only be provided in `main` (or a test), and its `Dep` needs `allow_ffi: true`.
- `test` is a keyword, so it cannot name a field. The JSON node type is `std.json.DocNode`; the character type is `std.text.Char`.

## Stage 5: web chatbots (2 January 2027)

OAuth for apps that cannot hold a key, off unless `ARIVU_PUBLIC_URL` is set. Contract in "Apps that sign in" in `docs/WEB.md`; steps for the owner in `docs/TUNNEL.md` and `docs/CONNECT.md`. `search` and `fetch` were added because OpenAI's developer page asks for them for deep research and company knowledge.

**Check still open:** ChatGPT and Claude web each save and find a memory.

### Decisions

- Registration is RFC 7591 only, and writes nothing (a signed client id). Client ID Metadata Documents are not advertised: Arivu would have to fetch addresses strangers send. Claude's and OpenAI's documents say they then register.
- The public name does not serve the website unless it is in `ARIVU_HOST`.
- The permission page is the one page without `Cross-Origin-Opener-Policy`, so an app that opened it in a window can still hear back.
- Schema step 5: tables `oauth`, `oauth_spent`. An upgrade from step 4 was tried with a copy made by the build before: keys and memories kept, `integrity_check` ok, and the older build then refuses the file (`newer_schema`). **Back up before the first start, and restart the running server after any new `./run.sh` command.**

### Known limits

- Not tried: the real Claude, ChatGPT, Gemini or Grok, a real Cloudflare Tunnel, or the permission page in a real browser.
- ChatGPT's per-tool `securitySchemes` are not sent: Blood's MCP package has no field for them. Every call already needs sign-in.
- The return address is matched exactly, so a loopback app that changes port must register again.
- A new password turns off every app that signed in; each has to connect again.
- An app can renew 10 times an hour; more is answered 429.
- Connecting the same app again adds another connection (`Claude 2`). Turn the old one off.
- While strangers keep guessing on the public name, the permission page there makes the owner wait too; the private address still works (see `TUNNEL.md`).
- Codes are held in memory: a restart within 2 minutes of "Allow" means connecting again.
- `ais.js` shows the public address section only when `ARIVU_PUBLIC_URL` is set.

### Blood traps found

- `let .Some(x) = w.field` gives a copy: changing `x` does not change `w.field`. Keep state that changes in its own field.
- A closure that captures cannot be kept in a `let`; write a function.
- `std.crypto.sha256` gives an array with no `view_of`; pass it straight to `std.enc`.
- `\u` in a string needs braces: `\u{202e}`.

## Stage 6: finish (2 January 2027)

`./check.sh` passes, now with a backup and restore test.

### Code

`tools/backup.py`, `tools/restore.py`, `tools/install-service.sh`, `tools/uninstall-service.sh`, `tests/ops/run_backup.py`, `tests/perf/run_perf.py`.

### How it behaves

- Backup: normal SQLite's online backup of `arivu.db` only, checked with `integrity_check`, then named `arivu-YYYY-MM-DD.db` in `~/arivu-backups` (`ARIVU_BACKUP_DIR`). The newest 14 daily files are kept. `state/ai.json` and the model are not included.
- Service: user units `arivu.service`, `arivu-backup.service` and `arivu-backup.timer` (02:30, made up after the next start if missed). Settings in `~/.config/arivu/arivu.env`, outside the repository. `Restart=always` every 5 seconds, so an address that is not there yet at boot is retried.
- Tried with temporary unit names on port 9049: the missing address was retried and the server came up once the setting was good; `kill -9` was restarted; the backup unit and timer worked; uninstall removed them. **Not tried: a real reboot.**
- The restore test runs 8 backups while the server saves, restores into an empty folder, and starts the server on it.

### Targets (release build, this server, 5,000 made-up memories)

Run again with `python3 -I tests/perf/run_perf.py BINARY [--large]`. Times are seen by a client on the same computer.

| Target (goal) | Sample-sized (480 bytes, 5,139 passages) | About 3 KB each (24,887 passages) |
|---|---|---|
| Server memory (under 150 MB) | 35 MB after start, 82 MB highest: met | 51 and 97 MB: met |
| Start (under 1 s) | 0.03 s, files not cached 0.48 s: met | 0.10 s, not cached 0.11 s: met |
| Start, once, on a file with no search index | 1.55 s: **over** | 8.53 s: **over** |
| Search (under 50 ms) | median 6 ms, worst 24 ms: met | median 29 ms, 95% 76 ms, worst 108 ms: **missed** |
| First website load (under 150 KB) | 102 KB signed in, 71 KB sign-in screen: met | 106 KB: met |
| Program and model (under 40 MB) | 10.1 + 17.7 = 27.7 MB: met | the same |

- **Missed: search with long memories.** About 1 search in 5 took over 50 ms, and the first search after a save had a median of 64 ms. Cost grows with passages, not memories (see stage 3).
- "Files not cached" only asks Linux to drop them; it is not a start after a real reboot.
- The first load was added up from the files and replies the pages ask for, with gzip and headers. No real browser was used.
- The memory number is the server process only, not the short-lived process that calls an AI provider.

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

## Stage 4: website server

The server side of `docs/WEB.md` is done and `./check.sh` passes (135 Blood tests, then `tests/mcp/run_mcp.py` and `tests/web/run_web.py`). The pages in `web/site/` are separate work; this section does not cover them, and they have not been tried in a real browser against this server.

### Commands

- `./run.sh password`: set the website password. Asks twice without showing it; when stdin is not a terminal it reads the first line. At least 10 characters. It signs every browser out and turns off every app that signed in (keys stay). It works while the server runs.
- Settings: `ARIVU_SITE` (default `./web/site`, relative to where Arivu is started), `ARIVU_HTTPS=1` (the cookie gets `Secure`; any value but `1`, `0` or empty stops the start).
- `python3 -I tests/web/run_web.py BINARY`: every route of `WEB.md` over real HTTP, about 4 s.

### Code

`web/`: `site.blood` files, `web.blood` who may call, `session.blood` sign in and out, `api.blood` routes, `input.blood` what is accepted, `reply.blood` headers and errors, `password.blood` hash and wait. `core/owner.blood` password record and sessions (schema step 3: tables `setting`, `session`); `core/views.blood` read calls for the pages.

### How it behaves

- Site files (`html`, `css`, `js`, `svg`, `woff2`, not hidden, three folders deep, 16 MiB in all) are read into memory at start-up. **Restart Arivu after changing a page.** A request path is only compared with that list. Answers have an `ETag` and `no-cache`, and are gzipped when the browser allows it.
- A request is judged from its head: a caller who is not signed in never makes Arivu read a body, except `/api/login` (8 KB at most).
- Password: Argon2id, 46 MiB, 6 passes, 1 lane; the cost is stored with the hash. Measured: 105 to 125 ms; server memory 11 MB at rest, 58 MB at the peak of a sign-in, back to 11 MB after.
- After 5 wrong passwords: wait 2, 4, 8, 16, 32, then 60 s, checked before hashing. The `http` package does not give a handler the caller's address, so callers are told apart by a cookie: signing in also sets `arivu_browser` (HMAC signed with a key in `setting`, `Path=/api/login`, kept 400 days, still there after signing out). A browser with a right signature has its own count (at most 256 are kept, the oldest dropped); everyone else shares one. A right password clears the count it was counted in, a restart clears all.
- Only `GET /api/session` and `POST /api/login` work without a session; everything else is refused from the head, before a body is read.
- The website (pages and `/api`) answers only when `Host` is an IPv4 or IPv6 address, `localhost`, or a name in `ARIVU_HOST` (comma separated; port and final dot ignored), against DNS rebinding. Anything else: 403, `unknown_host` on `/api`. **A Tailscale MagicDNS name must be added**, as must a Cloudflare host name later: `ARIVU_HOST=box.tail1234.ts.net ./run.sh`. `/mcp` and `/healthz` do not check it.
- A query counts its first 16 different words, on the website and in `memory_search`.
- A session ends 30 days after its last use (saved at most once an hour). The cookie itself is kept 400 days.
- Graph at 5,000 memories and 20,000 links (release): 15 to 21 ms, 384 KB. Same size: list 5 ms, search 16 ms, changes 4 ms.
- Errors beyond `WEB.md`: `bad_request` (400, unknown or wrong field, named), `forbidden` (403, no `X-Arivu` or foreign `Origin`), `unknown_host` (403), `too_large` (413). The other codes are `core.Error.code()`. With no password set, sign-in answers `wrong_password` and says to run `arivu password`. `title_taken` also carries `id`.
- `Origin` must be `http://` or `https://` followed by the `Host` header exactly.

### Known limits

- Search results past position 10,000 are not given.
- A list gives at most 199 entries a page. The graph stops at 50,000 memories and 200,000 links, without saying so. A memory shows at most 1,000 links of each kind.
- The one thread waits while a password is hashed. Strangers can make it hash 5 times at once and then once a minute; there is no limit on the other website calls.
- While someone keeps guessing, a browser that has never signed in (new, or its cookies cleared) can hardly get a turn: sign in from a known one, or stop the guesser.
- A rename, and undoing it, rewrites every memory that links to it in one go: with thousands of them every other request waits for seconds.
- 1,000 idle connections fill the server and others are refused (see stage 2); the website is affected too.
- Once this version has opened a memory file (server or `arivu password`), an older binary refuses it (`newer_schema`). Back up first and restart the running server.

### Blood traps found in stage 4

- A `$` in a string is written `$$`, not `\$`.
- A package's `caps` must cover every capability of its `http` dependency, and so must the `Dep` on that package. Asking for a password needs `.Tty`.
- `std.json.Doc` views the bytes it parsed: return it with `from { req }`, not from a temporary.
- `http.call` runs only `handle`; use `http.call_gated` to run `check_head` too. A route pattern `/api/*rest` catches the rest of a path.
- `std.sys.Stdio.read_all_bytes(max)` reads piped input; `std.sys.Tty.prompt_no_echo` refuses anything that is not a terminal.

## Logo (2 January 2027)

The owner chose "Apex with cursor". `site/logo.svg`, `site/logo-dark.svg` and `web/site/favicon.svg`; in the app it is the `logo` symbol in `web/site/icons.svg`, coloured by `.logo` in `style.css`. `./check.sh` passes; checked in Firefox. Published to GitHub and the live server.
