# Arivu plan: fix data loss, measure honestly, then accuracy, speed and a reflect loop

_This is the public copy; a few security and live-data details were removed. For product direction, SIMPLE_PLAN.md and UI_PLAN.md win over this file._

_Written by an Opus agent (extra-high effort) from static reading at `f51ad71`. Spot-checked afterwards against the code: first-section-only reads used by append and UI edits, UI archive, masking, upload handling, alias boost, and the ShellCheck CI failure all match. Other claims are not re-checked, and no bug has been reproduced by running it._

## 0. Bottom line
- **"Search 0/40" is an eval-script bug, not a retrieval result.** The Playwright failure is also a script bug. CI fails only on ShellCheck.
- **Reading the code turned up worse problems that MORNING.md does not mention.** Append and Web UI edits can silently drop most of a note. MCP clients also cannot see or reach most sections of multi-section notes.
- **Order:** back up, stop data loss, fix measurement, accuracy, speed/RAM/tokens, reflect loop, release.

**How I checked:** static reading, `gh`, earlier agent logs on this machine, and count-only queries on `data/memory.db` (opened immutable, so WAL content is excluded). I ran no server, test or build. Every bug below is confirmed by reading, not by reproduction.

**Other readings of the request:** "better performance" may mean the planning agent's own performance, or the owner may just want claude-reflect installed in Claude Code. Installing it is cheap and independent of this plan.

## 1. Current state

| Item | Status |
|---|---|
| CI on `f51ad71`: fmt, clippy, tests (5 unit + 16 integration), safety 27/27, Docker | Verified passing |
| CI ShellCheck | Verified failing since `9b3188c` |
| Import 31/40 | Verified in logs, but it counts facts in the preview JSON, not in stored notes |
| Search 0/40 | Invalid measurement |
| Phase A–F accuracy, ~7–9 ms p50, reranker ~4 s | Self-reported, unverified |
| Live service: `hybrid` / `g4d` / 0.90 / soft gate | Verified |

## 2. Root causes

### Reported failures
**Search 0/40**
- The final run made three calls to `search_notes` with the query `"FACT"`. That tool does not exist; the real one is `memory_search`.
- Two more mismatches would fail it even with the right name:
  - `FACT` does not match the token `fact01`.
  - `memory_search` returns at most 5 summary lines, never note bodies.
- The script was never committed.
- The `hybrid` + `raw` theory is a real trap but not the cause here. Maximum RRF is 2/61 = 0.033, below the 0.15 threshold, so every query is "Low match" (`src/tools.rs:631-634`).
- The script set no search config, so it ran on code defaults. The test service's log shows the same defaults: `hybrid_rerank`/`raw`, not the recommended config.

**Import 31/40** (all misses are OCR: scanned PDF 4/6, PNG 1/8)
- `pdftoppm` runs without `-r`, so 150 DPI (`src/webui.rs:1601`).
- `tesseract` runs with no upscaling or `--psm` (`src/webui.rs:1168-1171`).
- The fixtures used PIL's tiny default font. Inferred: part product, part fixture.

**Playwright**
- The script never filled the required TOTP field, so browser validation blocked submit (steps 106, 109).
- It then opened `/ui/import`, which is not a route. MORNING.md steps 3–4 (`/ui/import`, `/ui/search`) cannot be followed (`src/webui.rs:133-163`).

**CI**
- ShellCheck scans vendored `impeccable` scripts in `.agents/` and `.github/skills/`.
- It also flags SC2015 at `install.sh:150,152` and `scripts/arivu.sh:151`.

### Data loss and privacy (not previously reported)
1. **`get_note(None)` returns only the first section** (`src/storage.rs:1039-1045`), but callers treat it as the whole note:
   - `mode=append` and `mode=section` (`src/tools.rs:188-214`)
   - UI open-then-save (`src/webui.rs:794`, `871`) and UI append (`968-992`)
   - Export, compact, duplicate detection and fact-change detection

   One append rewrites the note as "first section + new text". `note_history` keeps the old copy. The existing test uses a single-section note, so it passes.
2. **Append without an id** on an existing title replaces the whole note (`src/tools.rs:188-194`).
3. **UI import defaults "conflict" to "update"**, overwriting a note that merely scored similar (`src/webui.rs:1264-1267`, `1299`, `1446`).
4. **UI Archive does not hide notes from agents.** It sets `work_status`, but search filters on `archived` (`src/webui.rs:912-920`, `src/storage.rs:1179`).
5. **UI secret masking needs hardening.** Details are in the private handover file.
6. **Aliases, next_step and similar MCP fields are never secret-scanned**, and the "masked" notice is discarded (`src/tools.rs:231`, `357-379`).
7. **Upload handling needs hardening** (step 1.6). Details are in the private handover file.
8. **Uploads over 256 KB fail** because the MCP body limit also covers the UI (`src/http.rs:172`).
9. **UI title edits report "Saved" but are not stored** (`src/storage.rs:934-936`).

### Accuracy
- **Sections are undiscoverable.** Search lines omit the matching section. `memory_get` lists headings from the first section only (`src/tools.rs:705-712`, `741`).
- **Text past 1,000 tokens in a section is unreadable over MCP** because there is no paging (`src/tools.rs:742-747`). UI imports put everything in one "Full cleaned text" section.
- **Alias boost is inverted in `hybrid`.** BM25 ranks are negative; the boost clamps them to 1.0, which sorts last and zeroes the gate feature (`src/tools.rs:499-505`, `920`).
- **UI edits re-index a whole note as one chunk**, using the query prefix (`src/webui.rs:858-870`). UI imports give every chunk the same summary (`1424`).
- **Ties are random:** candidates come from a `HashMap` (`src/storage.rs:1293`). UI search never ranks its results at all.
- **Gate features are noisy.** Term coverage counts stopwords by substring, and BM25/(1+BM25) saturates.

### Speed, RAM, reliability
- The reranker always loads, even in `hybrid` (`src/models.rs:97`), and runs after every save for auto-links (`src/tools.rs:399-411`), holding one of two model permits.
- Token counting shares the embedder lock, so `memory_get` can stall during ingest (`src/models.rs:116`, `382`).
- OCR and SQLite calls block async workers, and OCR has no timeout.
- Word splitting re-tokenises the buffer for every word (`src/models.rs:264-270`).
- `MODEL_CACHE_DIR` is documented but ignored (`src/config.rs:223`).
- The reindex backup copies only `memory.db`, not the WAL (`src/main.rs:175`).

## 3. Phased plan

### Phase 0: Protect live data (S)
- Back up with `VACUUM INTO`, and verify with `integrity_check` and row counts.
- Until Phase 1 ships, avoid UI edits and `append`/`section` on multi-section notes.
- **Accept:** the backup opens and counts match live, including WAL content.

### Phase 1: Stop data loss and leaks (M)

| Step | Files | Accept |
|---|---|---|
| 1.1 Add `get_note_full()`; use it in every edit, export, compact and duplicate path | `storage.rs`, `tools.rs`, `webui.rs` | 5-section note: append, section edit and UI save each keep all untouched sections byte-identical |
| 1.2 Append without id resolves by title or errors; updates without `source` keep existing status | `tools.rs`, `storage.rs` | Tests for both |
| 1.3 One shared `ingest_note()` for MCP, UI and import | new `src/ingest.rs` | Same input gives identical chunks on all three paths |
| 1.4 Real archive/restore from the UI, re-chunking on restore | `webui.rs`, `storage.rs` | UI-archived note absent from search, recent and get |
| 1.5 Mask all fields, fail closed, return the notice | `webui.rs`, `tools.rs` | A `BEGIN PRIVATE KEY` with no END line is rejected on every path |
| 1.6 Random temp names; separate upload limit (e.g. 20 MB); `spawn_blocking` with timeout | `webui.rs`, `http.rs` | Unsafe names are refused; 5 MB PDF imports |
| 1.7 Conflict defaults to "new"; title edits persist | `webui.rs`, `storage.rs` | Tests |

**Risk:** archive semantics change. Add a one-time migration for notes with `work_status='archived'`.

### Phase 2: Honest measurement and green CI (M; do 2.1 first)
- **2.1** `.github/workflows/ci.yml`: ShellCheck `ignore_paths` for `.agents` and `.github/skills`, pin the action, fix the three SC2015 notes.
- **2.2** Commit `eval/run_facts_eval.py` using the real tools and readable fonts. Score four stages separately: extracted, stored, right note in top 1/top 3, fact readable via `memory_get`.
- **2.3** Fix `eval/run_real_eval.py`: it inherits `GATE_SOFT` from the shell, does not parse `weak |` (line 322), and crashes on the non-JSON "Similar to N" reply (line 272).
- **2.4** Commit a Playwright test that computes TOTP and uses real routes.
- **2.5** Grow the golden set to at least 120 questions, about one third unanswerable, with a frozen holdout.
- **Accept:** all CI jobs green; two runs give identical scores; an unknown tool name aborts the eval instead of scoring 0.

### Phase 3: Retrieval accuracy (M–L; one change at a time, A/B on 2.5)
1. **Make sections reachable.** Search lines gain `§Section@part`. `memory_get` accepts that string in the existing `section` field and lists all headings. No schema growth.
2. Fix the alias boost, sort ties by chunk id, and rank UI search with the same scorer.
3. Tune FTS: column weights, stopword removal, porter stemming.
4. Refit the gate with stopword-free coverage and a better BM25 feature.
5. Make `hybrid`/`g4d`/0.90/soft the code defaults; refuse `hybrid`+`raw` at startup.
6. OCR: `-r 300`, upscale small images, `--psm 6` fallback.
7. Optional: rerank the top 5 only when the gate is unsure; retest `embeddinggemma`.

**Accept on holdout:**
- Fact readable end to end ≥ 95% for text formats and ≥ 90% for OCR with readable fonts.
- Top 1 ≥ 85%, top 3 ≥ 95%.
- Wrongly flagged ≤ 5%; unanswerable rejected ≥ 80%.

These are proposed targets; reset them once 2.5 gives a real baseline.

**Risk:** overfitting a small set. Porter needs an FTS rebuild, so back up first.

### Phase 4: Latency, RAM, tokens (M)
- Lazy-load the reranker; auto-link by cosine. Honour `MODEL_CACHE_DIR`.
- Separate the tokenizer from the embedder lock. Tokenise once when splitting.
- Reuse embeddings for unchanged chunks. Run DB work in `spawn_blocking` with a read connection.
- Omit empty fields from `memory_get`; compact `memory_recent` lines.
- Use `VACUUM INTO` for reindex and `deploy_live.sh` backups.

**Accept:**
- Idle RSS ≤ 350 MB in `hybrid` (logs show 475–495 MB on the eval box).
- Search p95 ≤ 50 ms, and ≤ 150 ms during a bulk import.
- `memory_get` metadata down ≥ 40%; `tools/list` still ≤ 2,000 chars.

### Phase 5: Reflect loop (L; section 4)

### Phase 6: Release (S)
- Correct README, HANDOFF and MORNING. Remove the feature-branch trigger in `release.yml`.
- Deploy with a backup in a planned restart, then tag `v0.1.0`.
- **Accept:** `deploy_live.sh --check` passes, a rollback is rehearsed, and the facts eval passes on the deployed build.

## 4. Reflect loop design

**What claude-reflect does:** prompt hooks match corrections, praise, guardrails and `remember:`; items queue with a confidence of about 0.55–0.90 and a decay period; `/reflect` lets the user apply, edit or skip; `/reflect-skills` drafts commands from repeated patterns. I found no secret redaction in its core utilities file, so Arivu must add its own.

**Why a separate table:** draft notes are already searchable (`src/storage.rs:1179`). Unreviewed text stored as drafts would reach agents.

```
learnings(id, user_id, kind, text, scope, origin, client,
  confidence, hits, sessions, first_seen, last_seen, decay_days,
  status, norm_hash, embedding, similar_to, target_note_id, risk_flags)
status: pending | approved | rejected | merged | expired
```
Never joined into `chunks`, FTS or vectors.

**Flow**
1. **Capture (0 tool tokens).**
   - A small Claude Code plugin in `integrations/arivu-reflect/`. Its `UserPromptSubmit` hook pattern-matches locally, masks secrets, and posts only matches ≤ 500 chars to `POST /reflect/capture`. 2 s timeout, silent on failure.
   - Clients without hooks call the existing `memory_save` with `type="learning"`; the server diverts it to the queue. No sixth tool, no new parameter.
2. **Dedup.**
   - Exact hash match raises `hits`.
   - Cosine ≥ ~0.92 proposes a merge, calibrated on labelled pairs.
   - Embeddings miss negation ("use npm" vs "don't use npm"), so differing negation or code tokens become a **conflict**, never a merge.
   - Rejected items stay suppressed for 90 days.
3. **Review.** A Web UI "Learnings" panel: approve, edit, reject, replace, scope (global or project), with origin and risk flags shown.
4. **Sync.**
   - Approval appends a bullet to `Preferences - Global` or `Preferences - <project>` through the fixed section edit, so `note_history` gives undo.
   - Cap each note at ~900 tokens so one `memory_get` returns it; past that, propose consolidation.
   - A `SessionStart` hook injects an approved-only digest of ≤ 300 tokens.
5. **Patterns to commands.** At ≥ 3 hits across ≥ 2 sessions, the UI offers a draft command file to download. The server never writes to client machines.

**Safety**
- Approval needs a UI session plus CSRF; it is impossible over MCP or with the capture token, and disabled under `WEB_NO_AUTH=1`.
- Use a separate capture-only token (queue append and digest read), so a leaked hook token cannot read notes.
- Hooks send only user-typed text, never tool output or web pages. MCP-origin items are labelled "agent-proposed" and cannot be bulk-approved.
- Mask on client and server; the server fails closed and drops the item.
- Flag URLs, shell commands, "ignore previous" phrasing and tool names.
- Limits: 10 captures/min, 200 pending, 30-day expiry.

**Files:** new `src/reflect.rs`; `storage.rs`, `http.rs`, `webui.rs`, `tools.rs`, `auth.rs`, `Instruction.md`, `integrations/arivu-reflect/`.

**Accept**
- 20 injection strings sent via MCP: none appear in search, get or digest before approval.
- 30 seeded secrets: none in the DB or logs.
- Capture precision ≥ 0.90 and recall ≥ 0.75 on 100 labelled prompts.
- Hook adds ≤ 150 ms p95 and never blocks when Arivu is down.
- `tools/list` size unchanged.

**Dependencies:** needs 1.1 (safe section edits), 1.5 (fail-closed masking) and 3.1 (readable sections).

## 5. Decisions for the owner
1. **Reflect scope:** build it into Arivu (recommended), or only install claude-reflect in Claude Code?
2. **Secrets:** mask and save (current code) or reject (README)? I recommend masking with a visible notice.
3. **Source of truth:** a changed Notion export overwrites edits made in Arivu. Should Notion or Arivu win?
4. **RAM ceiling:** stay on `bge-small`, or allow ~1.4 GB to retest `embeddinggemma` (self-reported 42/42 vs 38/42)?
5. **`remember:` items:** still require approval (recommended), or auto-approve?
6. **PR #1:** 69.5k added lines across 352 files, mostly vendored design skills. Keep them in the repo or split them out?
7. **Web login:** TOTP is only used for setup and passphrase reset, and reset needs TOTP alone. Require it at login too?
8. **Move to the new machine:** when should the old service be switched off?
9. **Old test service:** it was left on a public tunnel with setup unfinished. I did not check whether it is still up. Shut it down?

### Critical Files for Implementation
- src/storage.rs
- src/tools.rs
- src/webui.rs
- src/models.rs
- eval/run_real_eval.py

