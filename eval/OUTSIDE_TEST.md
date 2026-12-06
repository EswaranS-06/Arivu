# Outside & Local Curl Test Guide (Placeholders Only)

Replace `<EXTERNAL_HOST>`, `<PROXY_TOKEN>`, and `<APP_TOKEN>` with your own values. Never commit real tokens.

## 1. Local Checks (`127.0.0.1:8000`)

### 1a. Local no-auth (expected: `HTTP 401`)
```bash
curl -i -X POST http://127.0.0.1:8000/mcp \
  -H "Content-Type: application/json" -d '{}'
```

### 1b. Local bad `Host` header (expected: `HTTP 403`)
```bash
curl -i -X POST http://127.0.0.1:8000/mcp \
  -H "Host: evil.example.com" \
  -H "Content-Type: application/json" -d '{}'
```

### 1c. Local with `Bearer <APP_TOKEN>` (expected: `HTTP 200` + MCP initialize JSON/SSE)
```bash
curl -i -X POST http://127.0.0.1:8000/mcp \
  -H "Authorization: Bearer <APP_TOKEN>" \
  -H "Content-Type: application/json" \
  -H "Accept: application/json, text/event-stream" \
  -d '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"curl","version":"1"}}}'
```

## 2. Outside HTTPS Checks (`https://<EXTERNAL_HOST>`)

### 2a. Outside HTTPS no-auth (expected: `HTTP 401` after proxy token passes)
```powershell
curl.exe -i -X POST "https://<EXTERNAL_HOST>/mcp?_token=<PROXY_TOKEN>" `
  -H "Content-Type: application/json" -d "{}"
```

### 2b. Outside HTTPS with `Bearer <APP_TOKEN>` (expected: `HTTP 200`)
```powershell
curl.exe -i -X POST "https://<EXTERNAL_HOST>/mcp?_token=<PROXY_TOKEN>" `
  -H "Authorization: Bearer <APP_TOKEN>" `
  -H "Content-Type: application/json" `
  -H "Accept: application/json, text/event-stream" `
  -d '{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-03-26\",\"capabilities\":{},\"clientInfo\":{\"name\":\"pc\",\"version\":\"0.1\"}}}'
```

## 3. Verifying Reverse Proxy Forwards `Authorization` Header
- Check `$DATA_DIR/server.log`:
  - If the proxy strips `Authorization`, the server logs `POST /mcp -> 401` even when `-H "Authorization: Bearer <APP_TOKEN>"` was sent.
  - If the proxy forwards `Authorization`, the server logs `POST /mcp -> 200` (and never logs token values or query strings).
