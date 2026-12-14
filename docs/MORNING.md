# Arivu Morning Report (`feat/masking-lookup-edit-links` @ `f51ad71`)

## Public Test URL & Setup
- **URL:** `https://forever-navy-samples-idea.trycloudflare.com/ui/setup` (`HTTP/2 200`)
- **Setup code command (run on test machine):**
  ```bash
  sudo journalctl -u arivu-test.service -n 50 --no-pager | grep "WEB UI SETUP CODE"
  ```

## 5 Steps to Test
1. Open `https://forever-navy-samples-idea.trycloudflare.com/ui/setup` in your browser.
2. Run the setup-code command above on the test machine, enter the one-time setup code, scan the TOTP QR code, confirm a 6-digit TOTP code, and set your passphrase.
3. Paste a long chat or upload a PDF/DOCX/PNG on `/ui/import`, review the auto-suggested title + structured sections (`Summary`, `Key facts`, `Decisions`, `Open items`, `Next step`, `Change log`), and click **Confirm & Save**.
4. Open `/ui/search`, search for a fact near the end of your import, and verify matching lines appear.
5. Select notes on `/ui`, click **Copy for ChatGPT** (`1500` / `5000` / `10000`), and verify the compacted output.

## Verification Table

| Feature | Command | Actual Output | Status |
| --- | --- | --- | --- |
| Phase 0: Test machine setup & baseline | `cargo test` | `2` lib unit + `16` integration passed (`4.43s`) | **PASS** |
| Phase 1–2: RAG import & `/ui/api/compact` (`f51ad71`) | `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test` | `5` unit + `16` integration passed (`0` warnings) | **PASS** |
| Safety suite (test machine) | `python3 eval/run_safety.py` | `Summary: 27/27 checks passed.` | **PASS** |
| 40-fact eval (import + search) | 40-fact eval script (`long_chat`, `pdf`, `scanned_pdf`, `docx`, `png`) | Import: `31/40` (`long_chat` 10/10, `pdf` 8/8, `docx` 8/8, `scanned_pdf` 4/6, `png` 1/8; `477–495 MB` RSS, `1.6–2.0s`); search: `0/40` | **FAIL** (`31/40` < `40/40`) |
| Playwright E2E | Playwright on `/ui/setup` | `/ui/setup` rendered; submit stayed on `/ui/setup` | **FAIL** |
| GitHub Actions (`f51ad71`) | `gh run list --branch feat/masking-lookup-edit-links` | `Release` (`49350464059`) `success`; `CI` (`49350484128`) `failure` | **FAIL** (CI) |
| Live `systemd` + Cloudflare Tunnel | `curl -sI https://forever-navy-samples-idea.trycloudflare.com/ui/setup` | `HTTP/2 200` (`arivu-test.service` + `arivu-tunnel.service` active, fresh `/var/lib/arivu-overnight`) | **PASS** |
