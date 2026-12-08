# Arivu

**Arivu** is a fast, local-first personal memory [Model Context Protocol (MCP)](https://modelcontextprotocol.io/) server written in Rust. It exposes 5 compact MCP tools over Streamable HTTP for saving/updating, searching, reading, listing, and archiving markdown notes—designed for low RAM usage, high retrieval accuracy, and minimal token overhead for calling AI agents.

**Status:** Phases A–F complete; ready for fresh-VM rebuild and outside verification (see [`docs/HANDOFF.md`](docs/HANDOFF.md), [`docs/REBUILD.md`](docs/REBUILD.md), and [`docs/PHASES.md`](docs/PHASES.md)).

## Features

- **5-Tool Compact MCP Surface** (Streamable HTTP on `/mcp` and `/mcp/`):
  - `memory_save` — Save or update a markdown note by title (preserving previous versions in `note_history`), chunked by heading (`~400` tokens), with context-enriched embeddings and secret rejection.
  - `memory_search` — Hybrid retrieval (FTS5 BM25 + dense vector search merged via RRF + optional cross-encoder reranking + low-match gating) returning compact one-line summaries (`id | title | summary | ~tokens`).
  - `memory_get` — Fetch a note or a single `#` heading section, capped at `1000` tokens with a `truncated` flag.
  - `memory_recent` — List recent active notes.
  - `memory_forget` — Soft-archive a note so it is hidden from search without deleting history.
- **Hybrid Retrieval & Low-Match Gate**:
  - Embeddings: `Xenova/bge-small-en-v1.5` (384-d) via `fastembed` / ONNX Runtime (with optional `bge-base` or `embeddinggemma` support).
  - Reranker: `jinaai/jina-reranker-v1-turbo-en` cross-encoder.
  - Storage: SQLite (`WAL` mode, `FTS5`, `sqlite-vec`), plus optional Qdrant backend (`VECTOR_STORE=qdrant`).
  - Context-Enriched Chunks: Prepends `Title > Heading | one-line summary` before embedding and FTS5 indexing.
  - Low-Match Gate (`g4d` logistic gate): Abstains with `"Low match"` and closest IDs when query cosine, term coverage, and BM25 signals are weak.
- **Security & Privacy**:
  - **Bearer Auth**: 32-byte random token stored only as a SHA-256 hash (`data/token.sha256`).
  - **Host & Origin Allowlist**: Rejects unexpected `Host` or `Origin` headers with `403`.
  - **Secret Filter**: Rejects passwords, API keys, private key blocks, JWTs, credit card numbers, and national ID patterns in titles, tags, and markdown.
  - **Hardened Rate Limiter**: Token-bucket per-IP (pre-auth) and per-token (post-auth) limits, `RATE_BURST`, `10/min` failed-auth per-IP limit, bounded bucket map (`10,000` cap + 10-minute idle TTL), `Retry-After` on `429`, and `TRUST_PROXY=0` by default (ignores `X-Forwarded-For` unless explicitly enabled).
  - **Multi-User Isolation**: `user_id` scoping on SQLite queries and Qdrant payload filters.
- **Bulk Importer & Offline Audit**:
  - `import <dir> --audit` scans Markdown exports for secret-like patterns and excluded headings without opening SQLite or loading ML models.
  - `import <dir> --apply` performs incremental hash-checked upserts, strips Notion 32-hex ID suffixes, and skips configurable headings (`IMPORT_EXCLUDE_HEADINGS`).

## Quickstart

### Prerequisites

- Rust toolchain (`edition = 2024`, e.g. `rustc 1.85+`)
- C/C++ build tools and `pkg-config` for bundled SQLite / ONNX dependencies

### Build & Initialize Token

```bash
cargo build --release
./target/release/second-brain init-token
```

`init-token` prints the generated bearer token once to your terminal and stores only its SHA-256 hash in `DATA_DIR/token.sha256`.

### Run the Server

```bash
BIND_ADDR=127.0.0.1:8000 \
ALLOWED_HOSTS=127.0.0.1,localhost \
DATA_DIR=./data \
MODEL_CACHE_DIR=./data/models \
./target/release/second-brain serve
```

Or use the included helper script:

```bash
./start.sh
```

### CLI Subcommands

- `serve` (default) — Start the Streamable HTTP MCP server.
- `init-token` — Generate and store a new bearer token hash (if none exists).
- `rotate-token` — Replace the stored bearer token hash.
- `import <export_dir> [--user <id>] [--audit] [--apply]` — Audit or import a directory of Markdown notes (dry-run by default).
- `reindex [--user <id>]` — Re-embed all active notes in SQLite after switching `EMBED_MODEL`.

## Configuration

See [`.env.example`](.env.example) for a full template and [`docs/HANDOFF.md`](docs/HANDOFF.md) for all environment variables. Recommended search/gate settings: `SEARCH_MODE=hybrid`, `GATE_TYPE=g4d`, `LOW_MATCH_THRESHOLD=0.90`, `GATE_SOFT=1`.

| Variable | Code Default | Description |
| --- | --- | --- |
| `BIND_ADDR` | `127.0.0.1:8000` | Listen address |
| `DATA_DIR` | `./data` | Directory for `memory.db` and `token.sha256` |
| `MODEL_CACHE_DIR` | `$DATA_DIR/models` | Local cache for ONNX embedding/reranker models |
| `ALLOWED_HOSTS` | `127.0.0.1:8000,localhost:8000,127.0.0.1,localhost` | Comma-separated allowed `Host` / `Origin` values |
| `EMBED_MODEL` | `bge-small` | Embedding model (`bge-small`, `bge-base`, `embeddinggemma`) |
| `SEARCH_MODE` | `hybrid_rerank` | Retrieval mode (`hybrid` recommended, `hybrid_rerank`, `vector`, `keyword`) |
| `GATE_TYPE` | `raw` | Low-match gate (`g4d` recommended, `g4b`, `raw`, `g0`) |
| `LOW_MATCH_THRESHOLD` | `0.15` | Gate threshold (`0.90` recommended with `g4d`) |
| `GATE_SOFT` | `0` | `1` (recommended) returns compact `weak \| ...` on low-confidence hits |
| `CHUNK_CONTEXT` | `1` | Prepend `Title > Heading \| summary` to chunks |
| `RATE_LIMIT_PER_MIN` | `60` | Per-IP / per-token requests per minute (`0` disables) |
| `RATE_BURST` | `30` | Token-bucket burst capacity |
| `TRUST_PROXY` | `0` | Set `1` only behind a trusted reverse proxy (`X-Forwarded-For`) |
| `IMPORT_EXCLUDE_HEADINGS` | `change log,changelog` | Comma-separated heading substrings skipped on import |
| `VECTOR_STORE` | `sqlite` | Vector backend (`sqlite` or `qdrant`) |

## Documentation

- [`docs/HANDOFF.md`](docs/HANDOFF.md) — Architecture, 5 MCP tools, all env variables, eval numbers (Phases A–F), decisions, known issues, and next steps.
- [`docs/REBUILD.md`](docs/REBUILD.md) — Step-by-step guide to rebuild Arivu from an empty Ubuntu VM.
- [`docs/PHASES.md`](docs/PHASES.md) — Summary of Phases A–F.
- [`eval/OUTSIDE_TEST.md`](eval/OUTSIDE_TEST.md) — Local and outside HTTPS curl checks.

## Testing & Sample Evaluation

Run the Rust integration tests:

```bash
cargo test
```

Run the 27-check HTTP & security safety suite (starts a temporary server on `127.0.0.1`):

```bash
python3 eval/run_safety.py
```

Try the end-to-end importer and evaluation on the included synthetic sample notes:

```bash
./target/release/second-brain import examples/sample_notes --audit
EXPORT_DIR=./examples/sample_notes python3 eval/run_real_eval.py \
  --variant B --golden eval/sample/golden_sample.csv --split sample --gate-type raw --thresh 0.15
```

## License

Licensed under the **Apache License, Version 2.0** (see [LICENSE](LICENSE)).

### Dependency & Model Licenses

> Informational summary from `cargo metadata --format-version 1` (432 crates); not legal advice.

All 432 workspace and transitive Rust crates use permissive and weak-copyleft licences (0 GPL-only, AGPL-only, or unknown-licence crates):

- **Weak-copyleft / dual-licensed crates:**
  - `option-ext 0.2.0`: `MPL-2.0`
  - `r-efi 5.3.0`: `MIT OR Apache-2.0 OR LGPL-2.1-or-later`
  - `r-efi 6.0.0`: `MIT OR Apache-2.0 OR LGPL-2.1-or-later`
- **Top permissive licence expressions (429 crates):** `MIT OR Apache-2.0` (213), `MIT` (77), `Apache-2.0 OR MIT` (24), `MIT/Apache-2.0` (20), `Unicode-3.0` (18), `Apache-2.0` (17), `Unlicense OR MIT` (7), `BSD-3-Clause` (5), `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` (5), plus other `MIT`/`Apache-2.0`/`BSD`/`ISC`/`Zlib`/`Unlicense`/`CC0-1.0`/`CDLA-Permissive-2.0`/`0BSD`/`BSL-1.0` combinations.

| Model | Purpose | License |
| --- | --- | --- |
| `Xenova/bge-small-en-v1.5` | Default 384-d embeddings | MIT |
| `jinaai/jina-reranker-v1-turbo-en` | Optional cross-encoder reranker | Apache-2.0 |
