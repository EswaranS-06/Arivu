# Arivu — Handoff

*(Self-reported by agy, not independently checked. Items not directly measured in this session are marked `UNVERIFIED`.)*

## Current State

- **Repository:** `https://github.com/EswaranS-06/Arivu` (`main`)
- **Base Code Commit:** `f9e297d835973f135ae1238d1464fdc55bb12012` (Phases A–F complete; see `git rev-parse HEAD` for latest docs commits)
- **Version / Tag:** `v0.1.0` **not tagged yet** (pending fresh VM rebuild, outside proxy/curl checks, and Notion import on the new VM)
- **Live Server Note:** On the retiring VM, the Phase 1 server (`PID 72964`, `127.0.0.1:8000`) was left running untouched; `data/token.sha256` was never modified.

## Architecture

- **Language / Runtime:** Rust (`edition = 2024`), Tokio async runtime
- **HTTP / MCP:** `axum` (`0.8`) + `rmcp` (`3`, Streamable HTTP transport on `/mcp` and `/mcp/`)
- **Storage:** SQLite via `rusqlite` (`0.43`, bundled, `WAL` mode + `FTS5` full-text search) + `sqlite-vec` (`0.1`) for dense vector search; optional Qdrant backend (`VECTOR_STORE=qdrant`)
- **Embeddings & Reranking:** Local CPU ONNX via `fastembed` (`7`):
  - Default embedding model: `Xenova/bge-small-en-v1.5` (384-d, MIT)
  - Optional embedding models: `bge-base` (`Xenova/bge-base-en-v1.5`), `embeddinggemma` (parked)
  - Optional cross-encoder reranker: `jinaai/jina-reranker-v1-turbo-en` (Apache-2.0)
- **Chunking & Provenance:** Heading-based chunking (`~400` tokens), optional context header (`Title > Heading | summary`), SHA-256 content deduplication, `note_history` versioning, `status` (`active`, `draft`, `stale`, `archived`), and `user_id` isolation
- **Security:** 32-byte bearer token stored only as SHA-256 (`data/token.sha256`), `Host`/`Origin` allowlist (`403`), secret-pattern rejection in titles/tags/markdown/import, hardened per-IP & per-token rate limiter with `TRUST_PROXY=0` default

## 5 MCP Tools

1. `memory_save(title, markdown, type, tags)` — Save a new note or update an existing note by title; rejects secrets; checks duplicate (`>= 0.98`) and conflict (`>= 0.86`) cosine similarity.
2. `memory_search(query, limit<=5)` — Hybrid retrieval (FTS5 BM25 + dense vector search merged via RRF, optional reranker, and low-match gate). Returns compact one-line results (`id | title | summary | ~tokens`), `"Low match..."` / `"weak | ..."` (when `GATE_SOFT=1`), or `"No match."`.
3. `memory_get(id, section?)` — Fetch a full note or a single `#` heading section, capped at `1000` tokens with a `truncated` flag.
4. `memory_recent(limit)` — List recent active notes.
5. `memory_forget(id)` — Soft-archive a note (`status='archived'`) so it is hidden from search while preserving history.

## Environment Variables

| Variable | Code Default | Recommended | Meaning |
| --- | --- | --- | --- |
| `BIND_ADDR` | `127.0.0.1:8000` | `127.0.0.1:8000` | HTTP listen address |
| `ALLOWED_HOSTS` | `127.0.0.1:8000,localhost:8000,127.0.0.1,localhost` | `127.0.0.1:8000,localhost:8000,<EXTERNAL_HOST>` | Comma-separated allowed `Host` / `Origin` values |
| `DATA_DIR` | `./data` | `./data` | Directory for `memory.db` and `token.sha256` |
| `MODEL_CACHE_DIR` | `$DATA_DIR/models` | `./data/models` | Local ONNX model cache directory |
| `USER_ID` | `default` | `default` | Tenant/user isolation key |
| `SEARCH_MODE` | `hybrid_rerank` | **`hybrid`** | Retrieval mode (`hybrid`, `hybrid_rerank`, `vector`, `keyword`/`fts`) |
| `GATE_TYPE` | `raw` | **`g4d`** | Low-match gate (`g4d`, `g4b`, `raw`, `g0`) |
| `LOW_MATCH_THRESHOLD` | `0.15` | **`0.90`** | Threshold for low-match gate abstention |
| `GATE_SOFT` | `0` | **`1`** | When `1`, returns compact `weak \| id \| title \| snippet \| ~t` on low-confidence non-empty hits |
| `GATE_W` | `-4.0,5.0,2.5,1.5` | `-4.0,5.0,2.5,1.5` | Logistic weights for `g4d` (`bias, cos, cov, bm25`) |
| `GATE_COS` | `0.55` | `0.55` | Cosine threshold for `g4b` |
| `GATE_COV` | `0.50` | `0.50` | Term coverage threshold for `g4b` |
| `GATE_BM25` | `0.50` | `0.50` | BM25 threshold for `g4b` |
| `GATE_X` | `0.02` | `0.02` | Auxiliary gate parameter |
| `EMBED_MODEL` | `bge-small` | `bge-small` | Embedding model (`bge-small`, `bge-base`, `embeddinggemma`) |
| `EMBED_BATCH` | `16` | `16` | Embedding batch size |
| `EMBED_SORT` | `1` | `1` | Sort chunks by length before batching (`1`/`0`) |
| `CHUNK_TOKENS` | `400` | `400` | Target chunk size in tokens |
| `CHUNK_CONTEXT` | `1` | `1` | Prepend `Title > Heading \| summary` to chunks (`1`/`0`) |
| `DUP_SIM_THRESHOLD` | `0.98` | `0.98` | Cosine threshold for duplicate detection |
| `CONFLICT_SIM_THRESHOLD` | `0.86` | `0.86` | Cosine threshold for conflict warning |
| `IMPORT_EXCLUDE_HEADINGS` | `change log,changelog` | `change log,changelog` | Comma-separated heading substrings skipped on import |
| `IMPORT_TERMS` | `0` | `0` | Import term extraction flag (`0` recommended) |
| `RATE_LIMIT_PER_MIN` | `60` | `60` | Per-IP (pre-auth) and per-token (post-auth) requests/min (`0` = off) |
| `RATE_BURST` | `30` | `30` | Token-bucket burst capacity |
| `TRUST_PROXY` | `0` | `0` (`1` only after proxy test) | Trust `X-Forwarded-For` header (`1`/`0`) |
| `MAX_BODY_BYTES` | `262144` | `262144` | Max HTTP request body size in bytes (256 KiB) |
| `VECTOR_STORE` | `sqlite` | `sqlite` | Vector backend (`sqlite` or `qdrant`) |
| `QDRANT_URL` | `http://127.0.0.1:6334` | `http://127.0.0.1:6334` | Qdrant gRPC URL (if `VECTOR_STORE=qdrant`) |
| `QDRANT_API_KEY` | *(unset)* | *(unset)* | Optional Qdrant API key (never commit) |
| `QDRANT_COLLECTION` | `second_brain_chunks` | `second_brain_chunks` | Qdrant collection name |
| `QDRANT_HYBRID` | `0` | `0` | Enable Qdrant hybrid search (`1`/`0`) |

**Recommended production search & gate env:**
```bash
SEARCH_MODE=hybrid
GATE_TYPE=g4d
LOW_MATCH_THRESHOLD=0.90
GATE_SOFT=1
```

## Verification Results (Re-run Before VM Shutdown)

- `cargo test`: **14/14** integration tests passed (`0` failed, `0` ignored).
- `python3 eval/run_safety.py`: **27/27** safety/security checks passed.
- `secret_scan` on `examples/sample_notes`: `6` scanned, `0` flagged.

## Eval Summary (Phases A–F, Numbers Only)

- **Phase A:** Selected `SEARCH_MODE=hybrid`, `CHUNK_TOKENS=400`. `TEST2`: `21/24` `top1_any`, `24/24` `top3_any`, `6.9ms` p50.
- **Phase B:** `bge-small`: `38/42` (`TEST+TEST2`), `881 MiB` RSS, `77.6ms` p95. `bge-base`: `38/42`, `1299 MiB`, `87.5ms` p95. `embeddinggemma`: `42/42`, `1415 MiB`, `93.1ms` p95, `280.2s` ingest, `2.6 GiB` disk.
- **Phase C:** `tools/list` = `479.2` tokens (`<= 480`), `0` regression (`DEV` `13/17`, `TEST2` `21/24`).
- **Phase D:** Selected `g4d` (`7/11` CV no-ans, `18/24` `test3` no-ans, `12/12` `test3` `top1_any`, `7.2ms` p50). `EMBED_BATCH=16 + EMBED_SORT=1`: `65.62s` ingest, `1350.6 MiB` RSS. Importer: `47/47` added, `25` changelog skipped, `0.38s` incremental re-import.
- **Phase E:** `test4` (36q) added. Hardened rate limiter + `import --audit` + `examples/sample_notes` (6 notes, 12q) + dependency license audit (`432` crates: `0` GPL-only/AGPL-only/unknown).
- **Phase F:**
  - **F1:** Fixed `import --audit` to scan whole raw note before heading exclusion (`1` finding in excluded section on private export).
  - **F2:** Re-ran `test4` with `SEARCH_MODE=hybrid` (`g4d @ 0.85`: `10/12` `top1_any`, `12/12` `top3_any`, `0.9028` MRR, `13/24` `no_ans`, `0/12` `ans_flagged`, `8.6ms` p50; `sample`: `8/8` top-1, `4/4` `no_ans`).
  - **F3:** Added `GATE_SOFT=1`. Leave-One-Split-Out CV across 6 splits (`dev`, `test`, `test2`, `test3`, `test4`, `sample`) selected `g4d >= 0.90`: **`5.1%` mean answerable flagged, `93.8%` mean no-answer rejected** (`test4`: `1/12 = 8.3%` flagged, `19/24 = 79.2%` rejected, `90.9%` `top1_nonflag`).
  - **F4:** Pure ONNX `bge-small` embedding of `523` chunks (`102,734` tokens_est) = `48.01–51.45s` (`~2000–2140 tok/s`). Cross-note batching was `15.2%` faster (`94.39s` vs `111.33s`, below `20%` threshold) and reverted.
  - **F5:** Documented weak-copyleft/dual-licensed crates (`option-ext 0.2.0` `MPL-2.0`, `r-efi 5.3.0` & `6.0.0` `MIT OR Apache-2.0 OR LGPL-2.1-or-later`).
  - **F6:** Verified `TRUST_PROXY=0/1` and `fail_limiter` on port `8001` (`200` valid-token request immediately after 11 bad-token `401/429` attempts).

## Decisions Made

- Keep `bge-small` (`Xenova/bge-small-en-v1.5`) as default embedder and `SEARCH_MODE=hybrid` (`~8ms` p50, avoids `~4s` reranker latency).
- Use `GATE_TYPE=g4d`, `LOW_MATCH_THRESHOLD=0.90`, `GATE_SOFT=1` via env (code defaults preserved for backward compatibility).
- Keep `TRUST_PROXY=0` by default; enable `TRUST_PROXY=1` only after verifying reverse proxy `X-Forwarded-For` forwarding.
- Exclude `change log,changelog` headings on import (`IMPORT_EXCLUDE_HEADINGS`), while still auditing the whole raw note for secrets before exclusion.

## Parked Items

- **Neo4j** graph backend (not needed for current single-user scale).
- **E5** embedding models (not benchmarked).
- **`embeddinggemma`** (Phase E7 `UNVERIFIED` due to `< 4.5 GiB` free disk on old VM; can be retested on a new VM with sufficient disk).

## Known Issues

- **`TRUST_PROXY=0` behind a reverse proxy:** All clients share a single `"local"` IP rate-limit bucket, which can cause `429` lockouts under multi-client traffic. Must test `X-Forwarded-For` forwarding first before enabling `TRUST_PROXY=1`.
- **Ingest speed (`~48–68s` for 47 notes / 523 chunks):** Pure ONNX CPU embedding floor on shared host (`~2000–2140 tok/s`). Earlier Phase 4 `21s` measurement on another host/build is `UNVERIFIED`.
- **Old VM live server:** Retiring VM still ran the Phase 1 binary on `127.0.0.1:8000`; fresh VM needs full build, token init, and Notion import.

## Open Items & Exact Next Steps

1. Provision new Ubuntu VM and follow [`docs/REBUILD.md`](REBUILD.md).
2. Run `deploy_live.sh --check`, then deploy live on port `8000`.
3. Run `import <export_dir> --audit` and `import <export_dir> --apply` on a fresh Notion export.
4. Run outside HTTPS & `X-Forwarded-For` checks (`eval/OUTSIDE_TEST.md`), then set `TRUST_PROXY=1` if proxy forwards `X-Forwarded-For`.
5. Connect Claude custom connector (`https://<EXTERNAL_HOST>/mcp` + Bearer token).
6. Tag `v0.1.0` after outside checks and import succeed.
