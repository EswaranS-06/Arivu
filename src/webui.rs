use crate::auth::verify_passphrase_argon2;
use crate::config::AppConfig;
use crate::http::RateLimiter;
use crate::models::ModelEngine;
use crate::secrets::mask_secrets;
use crate::storage::{NewChunk, Storage};
use crate::vector_store::QdrantStore;
use axum::{
    Json, Router,
    extract::{Multipart, Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{Html, IntoResponse, Redirect, Response},
    routing::{get, post},
};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SESSION_COOKIE_NAME: &str = "arivu_session";
const SESSION_TTL: Duration = Duration::from_secs(24 * 3600);
const STAGING_TTL: Duration = Duration::from_secs(30 * 60);
const LOGIN_FAIL_PER_MIN: u32 = 5;

#[derive(Clone)]
struct SessionData {
    csrf_token: String,
    expires_at: Instant,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct StagedItem {
    pub index: usize,
    pub title: String,
    pub body: String,
    pub tags: Vec<String>,
    pub status: String, // "new" | "update" | "duplicate" | "conflict"
    pub existing_note_id: Option<i64>,
    pub existing_title: Option<String>,
    pub masked_secrets_count: usize,
}

struct StagedImport {
    items: Vec<StagedItem>,
    temp_dir: Option<PathBuf>,
    created_at: Instant,
}

pub struct WebUiState {
    pub storage: Arc<Storage>,
    pub models: Arc<ModelEngine>,
    pub config: Arc<AppConfig>,
    pub qdrant: Option<Arc<QdrantStore>>,
    sessions: Mutex<HashMap<String, SessionData>>,
    login_fail_limiter: RateLimiter,
    staging: Mutex<HashMap<String, StagedImport>>,
}

impl WebUiState {
    pub fn new(
        storage: Arc<Storage>,
        models: Arc<ModelEngine>,
        config: Arc<AppConfig>,
        qdrant: Option<Arc<QdrantStore>>,
    ) -> Self {
        Self {
            storage,
            models,
            config,
            qdrant,
            sessions: Mutex::new(HashMap::new()),
            login_fail_limiter: RateLimiter::new_with_burst(LOGIN_FAIL_PER_MIN, LOGIN_FAIL_PER_MIN),
            staging: Mutex::new(HashMap::new()),
        }
    }

    pub fn cleanup_expired_staging(&self) {
        let now = Instant::now();
        let mut expired_dirs = Vec::new();
        if let Ok(mut map) = self.staging.lock() {
            map.retain(|_, v| {
                if now.saturating_duration_since(v.created_at) >= STAGING_TTL {
                    if let Some(dir) = &v.temp_dir {
                        expired_dirs.push(dir.clone());
                    }
                    false
                } else {
                    true
                }
            });
        }
        for dir in expired_dirs {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

pub fn ui_router(state: Arc<WebUiState>) -> Router {
    Router::new()
        .route("/ui", get(ui_index))
        .route("/ui/", get(ui_index))
        .route("/ui/login", get(ui_login_page).post(ui_login_post))
        .route("/ui/logout", post(ui_logout_post))
        .route("/ui/api/me", get(api_me))
        .route("/ui/api/notes", get(api_list_notes))
        .route("/ui/api/search", get(api_search_notes))
        .route(
            "/ui/api/notes/{id}",
            get(api_get_note).post(api_update_note),
        )
        .route("/ui/api/notes/{id}/archive", post(api_archive_note))
        .route("/ui/api/notes/{id}/export", get(api_export_note))
        .route("/ui/api/import/preview", post(api_import_preview))
        .route("/ui/api/import/confirm", post(api_import_confirm))
        .route("/ui/api/import/cancel", post(api_import_cancel))
        .with_state(state)
}

fn random_hex_32() -> String {
    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0xf) as usize] as char);
    }
    out
}

fn extract_cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let cookie_hdr = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in cookie_hdr.split(';') {
        let part = part.trim();
        if let Some(val) = part.strip_prefix(name).and_then(|s| s.strip_prefix('=')) {
            return Some(val.trim());
        }
    }
    None
}

fn get_session(state: &WebUiState, headers: &HeaderMap) -> Option<(String, SessionData)> {
    let sid = extract_cookie(headers, SESSION_COOKIE_NAME)?;
    let now = Instant::now();
    let mut map = state.sessions.lock().ok()?;
    map.retain(|_, s| s.expires_at > now);
    map.get(sid).cloned().map(|s| (sid.to_string(), s))
}

fn verify_csrf(session: &SessionData, headers: &HeaderMap) -> bool {
    let provided = headers
        .get("x-csrf-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    !provided.is_empty() && provided == session.csrf_token
}

fn client_ip_from(headers: &HeaderMap, trust_proxy: bool) -> String {
    if trust_proxy {
        headers
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.split(',').next())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| "local".to_string())
    } else {
        "local".to_string()
    }
}

async fn ui_index(State(state): State<Arc<WebUiState>>, headers: HeaderMap) -> Response {
    if get_session(&state, &headers).is_none() {
        return Redirect::to("/ui/login").into_response();
    }
    Html(APP_HTML).into_response()
}

async fn ui_login_page(State(state): State<Arc<WebUiState>>, headers: HeaderMap) -> Response {
    if get_session(&state, &headers).is_some() {
        return Redirect::to("/ui").into_response();
    }
    Html(LOGIN_HTML).into_response()
}

#[derive(Deserialize)]
struct LoginReq {
    passphrase: String,
}

async fn ui_login_post(
    State(state): State<Arc<WebUiState>>,
    headers: HeaderMap,
    Json(body): Json<LoginReq>,
) -> Response {
    let ip = client_ip_from(&headers, state.config.trust_proxy);
    let fail_key = format!("ui_login_fail:{ip}");

    let stored_hash = match crate::auth::load_passphrase_hash(&state.config.passphrase_hash_path())
    {
        Ok(h) => h,
        Err(_) => {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(serde_json::json!({
                    "error": "Web UI passphrase not initialized. Run `second-brain init-passphrase` first."
                })),
            )
                .into_response();
        }
    };

    if !verify_passphrase_argon2(&body.passphrase, &stored_hash) {
        if let Err(retry_after) = state.login_fail_limiter.allow_with_retry(&fail_key) {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                [(header::RETRY_AFTER, retry_after.to_string())],
                Json(serde_json::json!({
                    "error": "Too many failed passphrase attempts. Please wait and try again.",
                    "retry_after": retry_after
                })),
            )
                .into_response();
        }
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Invalid passphrase" })),
        )
            .into_response();
    }

    let sid = random_hex_32();
    let csrf = random_hex_32();
    if let Ok(mut map) = state.sessions.lock() {
        map.insert(
            sid.clone(),
            SessionData {
                csrf_token: csrf.clone(),
                expires_at: Instant::now() + SESSION_TTL,
            },
        );
    }

    let cookie = format!("{SESSION_COOKIE_NAME}={sid}; HttpOnly; SameSite=Lax; Path=/ui");
    (
        StatusCode::OK,
        [(header::SET_COOKIE, cookie)],
        Json(serde_json::json!({ "ok": true, "csrf_token": csrf })),
    )
        .into_response()
}

async fn ui_logout_post(State(state): State<Arc<WebUiState>>, headers: HeaderMap) -> Response {
    let Some((sid, session)) = get_session(&state, &headers) else {
        return (StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
    };
    if !verify_csrf(&session, &headers) {
        return (StatusCode::FORBIDDEN, "Invalid CSRF token").into_response();
    }
    if let Ok(mut map) = state.sessions.lock() {
        map.remove(&sid);
    }
    let clear_cookie =
        format!("{SESSION_COOKIE_NAME}=; HttpOnly; SameSite=Lax; Path=/ui; Max-Age=0");
    (
        StatusCode::OK,
        [(header::SET_COOKIE, clear_cookie)],
        Json(serde_json::json!({ "ok": true })),
    )
        .into_response()
}

async fn api_me(State(state): State<Arc<WebUiState>>, headers: HeaderMap) -> Response {
    match get_session(&state, &headers) {
        Some((_, s)) => Json(serde_json::json!({
            "authenticated": true,
            "csrf_token": s.csrf_token
        }))
        .into_response(),
        None => (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "authenticated": false })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
struct ListQuery {
    archived: Option<u8>,
    limit: Option<usize>,
}

async fn api_list_notes(
    State(state): State<Arc<WebUiState>>,
    headers: HeaderMap,
    Query(q): Query<ListQuery>,
) -> Response {
    if get_session(&state, &headers).is_none() {
        return (StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
    }
    let limit = q.limit.unwrap_or(50).min(200);
    let show_archived = q.archived.unwrap_or(0) == 1;
    let notes = match state.storage.recent_notes(limit * 2) {
        Ok(n) => n,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    };
    let mut items = Vec::new();
    for n in notes {
        let rf = state
            .storage
            .get_note_row_fields("default", n.id)
            .unwrap_or_default();
        let is_archived = rf.work_status.eq_ignore_ascii_case("archived");
        if is_archived == show_archived {
            items.push(serde_json::json!({
                "id": n.id,
                "title": n.title,
                "tags": n.tags,
                "updated_at": n.updated_at,
                "status": if rf.work_status.is_empty() { "active" } else { rf.work_status.as_str() },
            }));
            if items.len() >= limit {
                break;
            }
        }
    }
    Json(serde_json::json!({ "notes": items })).into_response()
}

#[derive(Deserialize)]
struct SearchQuery {
    q: Option<String>,
    limit: Option<usize>,
}

async fn api_search_notes(
    State(state): State<Arc<WebUiState>>,
    headers: HeaderMap,
    Query(q): Query<SearchQuery>,
) -> Response {
    if get_session(&state, &headers).is_none() {
        return (StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
    }
    let query_str = q.q.unwrap_or_default();
    if query_str.trim().is_empty() {
        return Json(serde_json::json!({ "notes": [] })).into_response();
    }
    let limit = q.limit.unwrap_or(20).min(50);
    let q_emb = state.models.embed_query(&query_str).await.ok();
    let candidates =
        match state
            .storage
            .search_candidates_mode(&query_str, q_emb.as_deref(), limit, true)
        {
            Ok(c) => c,
            Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
        };
    let notes: Vec<_> = candidates
        .into_iter()
        .map(|c| {
            serde_json::json!({
                "id": c.note_id,
                "title": c.title,
                "snippet": c.content.chars().take(180).collect::<String>(),
            })
        })
        .collect();
    Json(serde_json::json!({ "notes": notes })).into_response()
}

async fn api_get_note(
    State(state): State<Arc<WebUiState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if get_session(&state, &headers).is_none() {
        return (StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
    }
    let detail = match state.storage.get_note(id, None) {
        Ok(Some(d)) => d,
        Ok(None) => return (StatusCode::NOT_FOUND, "Note not found").into_response(),
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    };
    let rf = state
        .storage
        .get_note_row_fields("default", id)
        .unwrap_or_default();
    Json(serde_json::json!({
        "id": detail.id,
        "title": detail.title,
        "body": detail.markdown,
        "tags": detail.tags,
        "created_at": detail.created_at,
        "updated_at": detail.updated_at,
        "status": if rf.work_status.is_empty() { "active" } else { rf.work_status.as_str() },
    }))
    .into_response()
}

#[derive(Deserialize)]
struct UpdateNoteReq {
    title: String,
    body: String,
    status: Option<String>,
}

async fn api_update_note(
    State(state): State<Arc<WebUiState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(req): Json<UpdateNoteReq>,
) -> Response {
    let Some((_, session)) = get_session(&state, &headers) else {
        return (StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
    };
    if !verify_csrf(&session, &headers) {
        return (StatusCode::FORBIDDEN, "Invalid CSRF token").into_response();
    }
    let masked_title = mask_secrets(&req.title)
        .map(|r| r.text)
        .unwrap_or(req.title);
    let masked_body = mask_secrets(&req.body).map(|r| r.text).unwrap_or(req.body);
    let emb = state
        .models
        .embed_query(&format!("{masked_title}\n{masked_body}"))
        .await
        .unwrap_or_else(|_| vec![0.0; state.models.vector_dim]);
    let chunks = vec![NewChunk {
        section: masked_title,
        content: masked_body.clone(),
        summary: String::new(),
        fts_content: masked_body.clone(),
        token_count: masked_body.split_whitespace().count(),
        embedding: emb,
    }];
    match state.storage.update_note(id, &masked_body, &chunks) {
        Ok(_) => {
            if let Some(status) = req.status {
                let _ = state.storage.update_note_row_fields(
                    "default",
                    id,
                    None,
                    Some(&status),
                    None,
                    None,
                    None,
                );
            }
            Json(serde_json::json!({ "ok": true })).into_response()
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    }
}

async fn api_archive_note(
    State(state): State<Arc<WebUiState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    let Some((_, session)) = get_session(&state, &headers) else {
        return (StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
    };
    if !verify_csrf(&session, &headers) {
        return (StatusCode::FORBIDDEN, "Invalid CSRF token").into_response();
    }
    match state.storage.update_note_row_fields(
        "default",
        id,
        None,
        Some("archived"),
        None,
        None,
        None,
    ) {
        Ok(_) => Json(serde_json::json!({ "ok": true, "status": "archived" })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    }
}

#[derive(Deserialize)]
struct ExportQuery {
    limit: Option<usize>,
}

async fn api_export_note(
    State(state): State<Arc<WebUiState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Query(q): Query<ExportQuery>,
) -> Response {
    if get_session(&state, &headers).is_none() {
        return (StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
    }
    let limit = match q.limit.unwrap_or(5000) {
        1500 => 1500,
        10000 => 10000,
        _ => 5000,
    };
    let detail = match state.storage.get_note(id, None) {
        Ok(Some(d)) => d,
        Ok(None) => return (StatusCode::NOT_FOUND, "Note not found").into_response(),
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    };
    let mut formatted = format!("# {}\n\n{}", detail.title, detail.markdown);
    if !detail.tags.is_empty() {
        formatted.push_str(&format!("\n\nTags: {}", detail.tags.join(", ")));
    }
    let char_count = formatted.chars().count();
    let truncated = if char_count > limit {
        let mut s: String = formatted.chars().take(limit.saturating_sub(3)).collect();
        s.push_str("...");
        s
    } else {
        formatted
    };
    Json(serde_json::json!({
        "text": truncated,
        "limit": limit,
        "truncated": char_count > limit,
    }))
    .into_response()
}

async fn api_import_preview(
    State(state): State<Arc<WebUiState>>,
    headers: HeaderMap,
    mut multipart: Multipart,
) -> Response {
    let Some((_, session)) = get_session(&state, &headers) else {
        return (StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
    };
    if !verify_csrf(&session, &headers) {
        return (StatusCode::FORBIDDEN, "Invalid CSRF token").into_response();
    }
    state.cleanup_expired_staging();

    let staging_id = random_hex_32();
    let temp_dir = std::env::temp_dir().join(format!("arivu_ui_{staging_id}"));
    let _ = std::fs::create_dir_all(&temp_dir);

    let mut extracted_chunks: Vec<(String, String)> = Vec::new();
    let mut errors: Vec<String> = Vec::new();

    while let Ok(Some(field)) = multipart.next_field().await {
        let name = field.name().unwrap_or("").to_string();
        let filename = field.file_name().map(str::to_string);
        if name == "paste_text" {
            if let Ok(text) = field.text().await
                && !text.trim().is_empty()
            {
                extracted_chunks.push(("Pasted Note".to_string(), text));
            }
        } else if let Some(fname) = filename {
            let bytes = match field.bytes().await {
                Ok(b) => b,
                Err(e) => {
                    errors.push(format!("{fname}: read error: {e}"));
                    continue;
                }
            };
            let ext = fname.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
            let temp_file = temp_dir.join(&fname);
            let _ = std::fs::write(&temp_file, &bytes);
            let text_res = match ext.as_str() {
                "md" | "txt" => String::from_utf8(bytes.to_vec())
                    .map_err(|e| format!("UTF-8 decode error: {e}")),
                "docx" => extract_docx_text(&bytes),
                "pdf" => {
                    let pdftotext_res = run_cli_extractor(
                        "pdftotext",
                        &[temp_file.to_string_lossy().as_ref(), "-"],
                    );
                    match pdftotext_res {
                        Ok(t) if !t.trim().is_empty() => Ok(t),
                        _ => extract_scanned_pdf(&temp_file, &temp_dir),
                    }
                }
                "png" | "jpg" | "jpeg" | "webp" | "tif" | "tiff" | "bmp" => run_cli_extractor(
                    "tesseract",
                    &[temp_file.to_string_lossy().as_ref(), "stdout"],
                ),
                _ => Err(format!("Unsupported file type: .{ext}")),
            };
            let _ = std::fs::remove_file(&temp_file);
            match text_res {
                Ok(t) if !t.trim().is_empty() => extracted_chunks.push((fname, t)),
                Ok(_) => errors.push(format!("{fname}: extracted text was empty")),
                Err(e) => errors.push(format!("{fname}: {e}")),
            }
        }
    }

    // Immediate cleanup of temp_dir since all files were extracted into memory
    let _ = std::fs::remove_dir_all(&temp_dir);

    if extracted_chunks.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": "No importable text found",
                "details": errors
            })),
        )
            .into_response();
    }

    let mut items = Vec::new();
    let mut idx = 0usize;
    for (default_title, raw_text) in extracted_chunks {
        for (title, body) in split_topics(&default_title, &raw_text) {
            let masked_title =
                mask_secrets(&title).unwrap_or_else(|_| crate::secrets::MaskResult {
                    text: title.clone(),
                    masked_count: 0,
                    masked_types: vec![],
                });
            let masked_body = mask_secrets(&body).unwrap_or_else(|_| crate::secrets::MaskResult {
                text: body.clone(),
                masked_count: 0,
                masked_types: vec![],
            });
            let masked_count = masked_title.masked_count + masked_body.masked_count;
            let (status, existing_id, existing_title) =
                classify_against_storage(&state.storage, &masked_title.text, &masked_body.text);
            items.push(StagedItem {
                index: idx,
                title: masked_title.text,
                body: masked_body.text,
                tags: vec!["imported".to_string()],
                status,
                existing_note_id: existing_id,
                existing_title,
                masked_secrets_count: masked_count,
            });
            idx += 1;
        }
    }

    if let Ok(mut map) = state.staging.lock() {
        map.insert(
            staging_id.clone(),
            StagedImport {
                items: items.clone(),
                temp_dir: None,
                created_at: Instant::now(),
            },
        );
    }

    Json(serde_json::json!({
        "staging_id": staging_id,
        "items": items,
        "warnings": errors
    }))
    .into_response()
}

#[derive(Deserialize)]
struct ConfirmImportReq {
    staging_id: String,
    selected_indices: Option<Vec<usize>>,
}

async fn api_import_confirm(
    State(state): State<Arc<WebUiState>>,
    headers: HeaderMap,
    Json(req): Json<ConfirmImportReq>,
) -> Response {
    let Some((_, session)) = get_session(&state, &headers) else {
        return (StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
    };
    if !verify_csrf(&session, &headers) {
        return (StatusCode::FORBIDDEN, "Invalid CSRF token").into_response();
    }

    let staged = state
        .staging
        .lock()
        .ok()
        .and_then(|mut m| m.remove(&req.staging_id));
    let Some(staged) = staged else {
        return (
            StatusCode::NOT_FOUND,
            "Staging session not found or expired",
        )
            .into_response();
    };
    if let Some(dir) = staged.temp_dir {
        let _ = std::fs::remove_dir_all(dir);
    }

    let mut saved_ids = Vec::new();
    for item in staged.items {
        if let Some(sel) = &req.selected_indices
            && !sel.contains(&item.index)
        {
            continue;
        }
        if item.status == "duplicate" {
            continue;
        }
        let title = mask_secrets(&item.title)
            .map(|r| r.text)
            .unwrap_or(item.title);
        let body = mask_secrets(&item.body)
            .map(|r| r.text)
            .unwrap_or(item.body);
        let emb = state
            .models
            .embed_query(&format!("{title}\n{body}"))
            .await
            .unwrap_or_else(|_| vec![0.0; state.models.vector_dim]);
        let chunks = vec![NewChunk {
            section: title.clone(),
            content: body.clone(),
            summary: String::new(),
            fts_content: body.clone(),
            token_count: body.split_whitespace().count(),
            embedding: emb,
        }];
        if let Ok(sr) = state
            .storage
            .save_note(&title, "note", &item.tags, &body, &chunks)
        {
            saved_ids.push(sr.id);
        }
    }

    Json(serde_json::json!({ "ok": true, "saved_ids": saved_ids })).into_response()
}

#[derive(Deserialize)]
struct CancelImportReq {
    staging_id: String,
}

async fn api_import_cancel(
    State(state): State<Arc<WebUiState>>,
    headers: HeaderMap,
    Json(req): Json<CancelImportReq>,
) -> Response {
    let Some((_, session)) = get_session(&state, &headers) else {
        return (StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
    };
    if !verify_csrf(&session, &headers) {
        return (StatusCode::FORBIDDEN, "Invalid CSRF token").into_response();
    }
    if let Ok(mut map) = state.staging.lock()
        && let Some(staged) = map.remove(&req.staging_id)
        && let Some(dir) = staged.temp_dir
    {
        let _ = std::fs::remove_dir_all(dir);
    }
    Json(serde_json::json!({ "ok": true })).into_response()
}

fn extract_scanned_pdf(pdf_path: &std::path::Path, temp_dir: &std::path::Path) -> Result<String, String> {
    let prefix = temp_dir.join("pdf_page");
    let prefix_str = prefix.to_string_lossy().to_string();
    let pdf_str = pdf_path.to_string_lossy().to_string();
    let _ = run_cli_extractor("pdftoppm", &["-png", &pdf_str, &prefix_str])?;
    let mut pages: Vec<std::path::PathBuf> = std::fs::read_dir(temp_dir)
        .map_err(|e| format!("read_dir failed: {e}"))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("pdf_page") && n.ends_with(".png"))
        })
        .collect();
    pages.sort();
    let mut combined = String::new();
    for page in pages {
        if let Ok(text) = run_cli_extractor("tesseract", &[page.to_string_lossy().as_ref(), "stdout"]) {
            if !text.trim().is_empty() {
                if !combined.is_empty() {
                    combined.push_str("\n\n");
                }
                combined.push_str(text.trim());
            }
        }
        let _ = std::fs::remove_file(&page);
    }
    if combined.trim().is_empty() {
        Err("scanned PDF OCR produced no text".to_string())
    } else {
        Ok(combined)
    }
}

fn run_cli_extractor(bin: &str, args: &[&str]) -> Result<String, String> {
    let out = std::process::Command::new(bin)
        .args(args)
        .output()
        .map_err(|e| format!("{bin} not available ({e})"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("{bin} failed: {}", err.trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

fn extract_docx_text(bytes: &[u8]) -> Result<String, String> {
    let reader = std::io::Cursor::new(bytes);
    let mut archive = zip::ZipArchive::new(reader).map_err(|e| format!("DOCX zip error: {e}"))?;
    let mut doc_xml = archive
        .by_name("word/document.xml")
        .map_err(|e| format!("DOCX missing word/document.xml: {e}"))?;
    let mut xml = String::new();
    doc_xml
        .read_to_string(&mut xml)
        .map_err(|e| format!("DOCX read error: {e}"))?;

    // Lightweight XML text extraction preserving paragraph breaks on </w:p>
    let mut out = String::new();
    let mut in_tag = false;
    let mut tag_buf = String::new();
    for ch in xml.chars() {
        if ch == '<' {
            in_tag = true;
            tag_buf.clear();
        } else if ch == '>' && in_tag {
            in_tag = false;
            if tag_buf == "/w:p" {
                out.push('\n');
            }
        } else if in_tag {
            tag_buf.push(ch);
        } else {
            out.push(ch);
        }
    }
    Ok(out)
}

fn split_topics(default_title: &str, raw: &str) -> Vec<(String, String)> {
    let mut sections: Vec<(String, String)> = Vec::new();
    let mut cur_title = default_title.to_string();
    let mut cur_body = String::new();
    let mut saw_heading = false;

    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some(h) = trimmed
            .strip_prefix("# ")
            .or_else(|| trimmed.strip_prefix("## "))
        {
            if saw_heading && !cur_body.trim().is_empty() {
                sections.push((cur_title.clone(), cur_body.trim().to_string()));
                cur_body.clear();
            }
            saw_heading = true;
            cur_title = h.trim().to_string();
        } else {
            cur_body.push_str(line);
            cur_body.push('\n');
        }
    }
    if !cur_body.trim().is_empty() {
        sections.push((cur_title, cur_body.trim().to_string()));
    }
    if sections.is_empty() && !raw.trim().is_empty() {
        sections.push((default_title.to_string(), raw.trim().to_string()));
    }
    sections
}

fn classify_against_storage(
    storage: &Storage,
    title: &str,
    body: &str,
) -> (String, Option<i64>, Option<String>) {
    if let Ok(recent) = storage.recent_notes(200) {
        for n in recent {
            if n.title.eq_ignore_ascii_case(title.trim()) {
                if let Ok(Some(detail)) = storage.get_note(n.id, None) {
                    if detail.markdown.trim() == body.trim() {
                        return ("duplicate".to_string(), Some(n.id), Some(n.title));
                    }
                    return ("conflict".to_string(), Some(n.id), Some(n.title));
                }
                return ("update".to_string(), Some(n.id), Some(n.title));
            }
        }
    }
    ("new".to_string(), None, None)
}

const LOGIN_HTML: &str = r#"<!doctype html>
<html lang="en">
<head><meta charset="utf-8"><title>Arivu Web UI - Sign In</title>
<style>
body{font-family:system-ui,sans-serif;max-width:420px;margin:80px auto;padding:0 16px;background:#0f172a;color:#e2e8f0}
.card{background:#1e293b;padding:24px;border-radius:12px;border:1px solid #334155}
input,button{width:100%;padding:10px;margin-top:10px;border-radius:8px;border:1px solid #475569;box-sizing:border-box}
input{background:#0f172a;color:#f8fafc}
button{background:#3b82f6;color:#fff;border:none;font-weight:600;cursor:pointer}
.err{color:#f87171;margin-top:10px;font-size:14px}
</style></head>
<body>
<div class="card">
<h2>Arivu Web UI</h2>
<form id="f">
<input id="p" type="password" placeholder="Enter passphrase" required autofocus />
<button type="submit">Sign In</button>
<div id="err" class="err"></div>
</form>
</div>
<script>
document.getElementById('f').onsubmit = async (e) => {
  e.preventDefault();
  const r = await fetch('/ui/login', {
    method: 'POST',
    headers: {'Content-Type': 'application/json'},
    body: JSON.stringify({passphrase: document.getElementById('p').value})
  });
  if (r.ok) { location.href = '/ui'; return; }
  const j = await r.json().catch(() => ({}));
  document.getElementById('err').textContent = j.error || 'Sign in failed';
};
</script>
</body></html>"#;

const APP_HTML: &str = r#"<!doctype html>
<html lang="en">
<head><meta charset="utf-8"><title>Arivu Web UI</title>
<style>
body{font-family:system-ui,sans-serif;max-width:1040px;margin:24px auto;padding:0 16px;background:#0f172a;color:#e2e8f0}
header{display:flex;justify-content:space-between;align-items:center;margin-bottom:20px}
.row{display:flex;gap:12px;flex-wrap:wrap;align-items:center}
.card{background:#1e293b;padding:16px;border-radius:10px;border:1px solid #334155;margin-bottom:16px}
input,textarea,select,button{padding:8px 12px;border-radius:6px;border:1px solid #475569;background:#0f172a;color:#f8fafc}
button{background:#3b82f6;border:none;cursor:pointer;font-weight:600}
button.sec{background:#334155}
.note{padding:10px;border-bottom:1px solid #334155;cursor:pointer}
.note:hover{background:#273549}
</style></head>
<body>
<header>
  <h2>Arivu Knowledge Base</h2>
  <div class="row">
    <button class="sec" onclick="loadNotes(0)">Active</button>
    <button class="sec" onclick="loadNotes(1)">Archived</button>
    <button class="sec" onclick="logout()">Logout</button>
  </div>
</header>

<div class="card">
  <h3>Search</h3>
  <div class="row">
    <input id="q" placeholder="Search notes..." style="flex:1" />
    <button onclick="searchNotes()">Search</button>
  </div>
</div>

<div class="card">
  <h3>Local Import (Paste, MD, TXT, PDF, DOCX, Image)</h3>
  <textarea id="paste" rows="3" style="width:100%;box-sizing:border-box" placeholder="Paste text here..."></textarea>
  <div class="row" style="margin-top:8px">
    <input id="files" type="file" multiple />
    <button onclick="previewImport()">Preview Import</button>
  </div>
  <div id="preview"></div>
</div>

<div class="row" style="align-items:flex-start">
  <div class="card" style="flex:1;min-width:300px">
    <h3>Notes</h3>
    <div id="list"></div>
  </div>
  <div class="card" style="flex:1;min-width:320px" id="detail">
    <h3>Select a note</h3>
  </div>
</div>

<script>
let CSRF = '';
let currentNoteId = null;

async function init() {
  const r = await fetch('/ui/api/me');
  if (!r.ok) { location.href = '/ui/login'; return; }
  const j = await r.json();
  CSRF = j.csrf_token;
  loadNotes(0);
}

async function logout() {
  await fetch('/ui/logout', { method: 'POST', headers: {'X-CSRF-Token': CSRF} });
  location.href = '/ui/login';
}

async function loadNotes(archived) {
  const r = await fetch('/ui/api/notes?archived=' + archived);
  const j = await r.json();
  renderList(j.notes || []);
}

async function searchNotes() {
  const q = document.getElementById('q').value;
  const r = await fetch('/ui/api/search?q=' + encodeURIComponent(q));
  const j = await r.json();
  renderList(j.notes || []);
}

function renderList(notes) {
  const el = document.getElementById('list');
  el.innerHTML = notes.map(n => `<div class="note" onclick="openNote(${n.id})"><b>${esc(n.title)}</b><br><small>${esc((n.tags||[]).join(', '))}</small></div>`).join('') || '<p>No notes</p>';
}

async function openNote(id) {
  currentNoteId = id;
  const r = await fetch('/ui/api/notes/' + id);
  const n = await r.json();
  document.getElementById('detail').innerHTML = `
    <input id="ed_title" value="${esc(n.title)}" style="width:100%;box-sizing:border-box;margin-bottom:8px" />
    <textarea id="ed_body" rows="8" style="width:100%;box-sizing:border-box">${esc(n.body)}</textarea>
    <div class="row" style="margin-top:8px">
      <button onclick="saveNote(${n.id})">Save</button>
      <button class="sec" onclick="archiveNote(${n.id})">Archive</button>
      <select id="gpt_limit"><option value="1500">1500 chars</option><option value="5000" selected>5000 chars</option><option value="10000">10000 chars</option></select>
      <button class="sec" onclick="copyChatGPT(${n.id})">Copy for ChatGPT</button>
    </div>
    <div id="msg" style="margin-top:8px"></div>`;
}

async function saveNote(id) {
  const r = await fetch('/ui/api/notes/' + id, {
    method: 'POST',
    headers: {'Content-Type': 'application/json', 'X-CSRF-Token': CSRF},
    body: JSON.stringify({title: document.getElementById('ed_title').value, body: document.getElementById('ed_body').value})
  });
  document.getElementById('msg').textContent = r.ok ? 'Saved' : 'Save failed';
  loadNotes(0);
}

async function archiveNote(id) {
  await fetch('/ui/api/notes/' + id + '/archive', { method: 'POST', headers: {'X-CSRF-Token': CSRF} });
  loadNotes(0);
}

async function copyChatGPT(id) {
  const limit = document.getElementById('gpt_limit').value;
  const r = await fetch('/ui/api/notes/' + id + '/export?limit=' + limit);
  const j = await r.json();
  await navigator.clipboard.writeText(j.text).catch(() => {});
  document.getElementById('msg').textContent = 'Copied (' + j.text.length + '/' + limit + ' chars)';
}

async function previewImport() {
  const fd = new FormData();
  const paste = document.getElementById('paste').value;
  if (paste) fd.append('paste_text', paste);
  for (const f of document.getElementById('files').files) fd.append('file', f);
  const r = await fetch('/ui/api/import/preview', { method: 'POST', headers: {'X-CSRF-Token': CSRF}, body: fd });
  const j = await r.json();
  if (!r.ok) { document.getElementById('preview').textContent = j.error || 'Preview failed'; return; }
  document.getElementById('preview').innerHTML = (j.items||[]).map(i => `<div>[${esc(i.status)}] <b>${esc(i.title)}</b> (masked: ${i.masked_secrets_count})</div>`).join('') +
    `<div class="row" style="margin-top:8px"><button onclick="confirmImport('${j.staging_id}')">Confirm & Save</button><button class="sec" onclick="cancelImport('${j.staging_id}')">Cancel</button></div>`;
}

async function confirmImport(sid) {
  await fetch('/ui/api/import/confirm', { method: 'POST', headers: {'Content-Type': 'application/json', 'X-CSRF-Token': CSRF}, body: JSON.stringify({staging_id: sid}) });
  document.getElementById('preview').innerHTML = 'Imported!';
  document.getElementById('paste').value = '';
  loadNotes(0);
}

async function cancelImport(sid) {
  await fetch('/ui/api/import/cancel', { method: 'POST', headers: {'Content-Type': 'application/json', 'X-CSRF-Token': CSRF}, body: JSON.stringify({staging_id: sid}) });
  document.getElementById('preview').innerHTML = 'Cancelled';
}

function esc(s){return String(s||'').replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));}
init();
</script>
</body></html>"#;
