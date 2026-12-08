# Phase History (Phases A–F)

*(Self-reported by agy, not independently checked. Numbers only; no private note text.)*

## Phase A — Retrieval & Eval Baseline
- Fixed multi-note evaluation and deduplicated search results by `note_id`.
- Compared 6 retrieval modes on `DEV` and `TEST2` (`30` questions).
- Selected `SEARCH_MODE=hybrid`, `CHUNK_TOKENS=400` (`21/24` `top1_any`, `24/24` `top3_any`, `6.9ms` p50).

## Phase B — Embedding Model Benchmark
- Benchmarked `bge-small` (`38/42` `TEST+TEST2`, `881 MiB` RSS, `77.6ms` p95), `bge-base` (`38/42`, `1299 MiB`, `87.5ms` p95), and `embeddinggemma` (`42/42`, `1415 MiB`, `93.1ms` p95, `280.2s` ingest, `2.6 GiB` disk).
- Kept `bge-small` as default; `embeddinggemma` parked due to disk budget.

## Phase C — Schema, Provenance & Token Budget
- Added idempotent schema migration, `note_history` versioning, `status` (`active`/`draft`/`stale`/`archived`), `content_hash`, duplicate (`0.98`) and conflict (`0.86`) cosine checks, and compact tool descriptions (`tools/list = 479.2` tokens `<= 480`).
- Zero regression on `DEV` (`13/17`) and `TEST2` (`21/24`); `cargo test` `7/7`; `run_safety.py` `27/27`.

## Phase D — Cheap Gate, Batching, Importer & Rate Limit
- **D1:** Implemented `g4a`–`g4d` logistic/threshold gates without reranker; selected `g4d` (`7/11` CV no-ans, `18/24` `test3` no-ans, `12/12` `test3` `top1_any`, `7.2ms` p50).
- **D2:** Selected `EMBED_BATCH=16` + `EMBED_SORT=1` (`65.62s` ingest, `1350.6 MiB` RSS).
- **D3:** Added `meta` table model-switch refusal and `reindex` CLI.
- **D4:** Added `second-brain import` CLI (dry-run default, `--apply`, SHA-256 incremental updates, changelog skip, secret rejection; `47/47` added, `0.38s` re-import).
- **D7–D8:** Added `deploy_live.sh --check` and in-memory token-bucket rate limiter (`RATE_LIMIT_PER_MIN=60`).

## Phase E — Public Repo, Rate Limiter Hardening, Audit & `test4`
- **E0–E1:** Initialized Git repo, `.gitignore`, `scripts/hooks/pre-commit`, and pushed to `EswaranS-06/Arivu`.
- **E3:** Investigated ingest latency (`68.30s` default vs `65.18s` with dup/conflict off — ONNX CPU embedding is the main cost).
- **E4:** Hardened rate limiter (`TRUST_PROXY=0` default, `RATE_BURST=30`, `10/min` failed-auth limit, `10,000` bucket cap + 10m idle TTL, `Retry-After` on `429`).
- **E5:** Added `IMPORT_EXCLUDE_HEADINGS` and offline `import <dir> --audit`.
- **E6–E8:** Created held-out `test4` (`36` questions) and synthetic `examples/sample_notes/` + `eval/sample/golden_sample.csv`; audited `432` crate licenses; wrote public `README.md`.

## Phase F — Audit Fix, `GATE_SOFT`, LOSO CV & Proxy Verification
- **F1:** Fixed `import --audit` to scan whole raw notes before heading exclusion (`secret_in_excluded_sections` reports `(title, heading, line, rule)` without matched text).
- **F2:** Re-ran `test4` with `SEARCH_MODE=hybrid` (`g4d @ 0.85`: `10/12` `top1_any`, `12/12` `top3_any`, `0/12` flagged, `13/24` `no_ans`, `8.6ms` p50).
- **F3:** Added `GATE_SOFT=1` compact `weak | ...` fallback; Leave-One-Split-Out CV across 6 splits selected `g4d >= 0.90` (`5.1%` mean answerable flagged, `93.8%` mean no-answer rejected; `test4`: `8.3%` flagged, `79.2%` rejected).
- **F4:** Measured pure ONNX embedding floor (`48.01–51.45s` for `523` chunks); reverted cross-note batching (`15.2%` speedup `< 20%` threshold).
- **F5:** Documented weak-copyleft/dual-licensed crates (`option-ext`, `r-efi`) in `README.md`.
- **F6:** Verified `TRUST_PROXY=0/1` and `fail_limiter` on port `8001`.
