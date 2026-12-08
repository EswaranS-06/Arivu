# Rebuilding Arivu on a Fresh Ubuntu VM

*(Self-reported by agy, not independently checked.)*

## 1. OS Packages

```bash
sudo apt-get update
sudo apt-get install -y build-essential pkg-config libssl-dev python3 git curl sqlite3 openssl
```

## 2. Install Rust Toolchain

Arivu uses Rust `edition = 2024` (requires `rustc 1.85+`; tested on `rustc 1.99.0`):

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
source "$HOME/.cargo/env"
rustc --version
cargo --version
```

## 3. Clone Repository & Install Pre-Commit Hook

```bash
git clone https://github.com/EswaranS-06/Arivu.git
cd Arivu
cp scripts/hooks/pre-commit .git/hooks/pre-commit
chmod +x .git/hooks/pre-commit
```

*(Optional)* If you keep a local private-terms list, place it at `.git/private-terms.txt` (never commit it).

## 4. Build Release Binary

```bash
cargo build --release
```

Verify unit/integration tests and the 27-check safety suite:

```bash
cargo test
python3 eval/run_safety.py
```

## 5. Data Directory & Token Initialization

```bash
mkdir -p data data/models
chmod 700 data data/models
./target/release/second-brain init-token
```

- `init-token` prints the 32-byte bearer token **once** to your terminal and writes only its SHA-256 hash to `data/token.sha256` (`chmod 600`).
- Save the printed token in your password manager immediately. It is never stored in the repo or in Notion.
- To rotate later: `./target/release/second-brain rotate-token`.

## 6. Model Download

Arivu uses `fastembed` (`7`) to download ONNX models from HuggingFace into `MODEL_CACHE_DIR` (`./data/models` by default) on first run (`serve`, `import`, or `reindex`):

- **Default embedding model:** `Xenova/bge-small-en-v1.5` (384-d, MIT license)
- **Optional reranker (only if `SEARCH_MODE=hybrid_rerank`):** `jinaai/jina-reranker-v1-turbo-en` (Apache-2.0 license)
- **Checksums:** Managed by `fastembed` / HuggingFace Hub (`UNVERIFIED` pinned checksums in repo).

Ensure at least `2 GiB` free disk for `bge-small` + reranker (or `>= 5 GiB` if testing `embeddinggemma`).

## 7. Environment Setup

```bash
cp .env.example .env
chmod 600 .env
```

Edit `.env` and set `ALLOWED_HOSTS` to include your external hostname (e.g. `127.0.0.1:8000,localhost:8000,<EXTERNAL_HOST>`), plus the recommended Phase F settings:

```bash
SEARCH_MODE=hybrid
GATE_TYPE=g4d
LOW_MATCH_THRESHOLD=0.90
GATE_SOFT=1
RATE_LIMIT_PER_MIN=60
RATE_BURST=30
TRUST_PROXY=0
IMPORT_EXCLUDE_HEADINGS="change log,changelog"
EMBED_MODEL=bge-small
EMBED_BATCH=16
EMBED_SORT=1
CHUNK_TOKENS=400
CHUNK_CONTEXT=1
```

## 8. Import a Fresh Notion Export

Export your Notion workspace as Markdown & CSV, unzip it to `<EXPORT_DIR>`, and always run `--audit` first:

```bash
./target/release/second-brain import <EXPORT_DIR> --audit
```

Review any `secret_notes`, `secret_sections`, or `secret_in_excluded_sections` findings. When clean, apply the import:

```bash
./target/release/second-brain import <EXPORT_DIR> --apply
```

## 9. Verify & Deploy Live Server

Run the read-only copy check on port `8001` first (never modifies live `data/` or `token.sha256`):

```bash
./deploy_live.sh --check
```

Then start/deploy on port `8000`:

```bash
ALLOWED_HOSTS="127.0.0.1:8000,localhost:8000,<EXTERNAL_HOST>" ./deploy_live.sh
```

Or run directly via `./start.sh` (which sources `.env`).

## 10. Outside Curl & Proxy Checks (`TRUST_PROXY`)

Follow [`eval/OUTSIDE_TEST.md`](../eval/OUTSIDE_TEST.md) from your local PC:

1. Verify `https://<EXTERNAL_HOST>/mcp` without auth returns `401`.
2. Verify `https://<EXTERNAL_HOST>/mcp` with `Authorization: Bearer <APP_TOKEN>` returns `200` (proving the reverse proxy does not strip `Authorization`).
3. Verify `X-Forwarded-For` handling: check `data/server.log` and test rate limiting before changing `TRUST_PROXY=0` to `TRUST_PROXY=1`. If the reverse proxy sends real client IPs in `X-Forwarded-For`, set `TRUST_PROXY=1` in `.env` and restart so clients do not share one bucket.

## 11. Connect as a Custom Connector in Claude

1. Open Claude -> **Settings -> Connectors -> Add custom connector**.
2. Set the MCP Server URL to `https://<EXTERNAL_HOST>/mcp`.
3. Configure Bearer authentication with `<APP_TOKEN>` (from Step 5).
4. Verify `tools/list` shows the 5 `memory_*` tools (`memory_save`, `memory_search`, `memory_get`, `memory_recent`, `memory_forget`).
