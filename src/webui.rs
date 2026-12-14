use crate::auth::{
    generate_totp_secret_base32, hash_passphrase_argon2, load_totp_secret, totp_qr_base64,
    verify_passphrase_argon2, verify_totp_code, write_hash_file, write_totp_secret,
};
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
const PREAUTH_CSRF_COOKIE: &str = "arivu_preauth_csrf";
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
    pub suggestions: Vec<String>,
    pub body: String,
    pub tags: Vec<String>,
    pub status: String, // "new" | "update" | "duplicate" | "conflict"
    pub action: String, // "new" | "update" | "skip"
    pub existing_note_id: Option<i64>,
    pub existing_title: Option<String>,
    pub masked_secrets_count: usize,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub change_log: Vec<String>,
    #[serde(default)]
    pub related_note_ids: Vec<i64>,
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
    totp_fail_limiter: RateLimiter,
    setup_code: Mutex<Option<String>>,
    pending_totp_secret: Mutex<Option<String>>,
    staging: Mutex<HashMap<String, StagedImport>>,
}

impl WebUiState {
    pub fn new(
        storage: Arc<Storage>,
        models: Arc<ModelEngine>,
        config: Arc<AppConfig>,
        qdrant: Option<Arc<QdrantStore>>,
    ) -> Self {
        let passphrase_path = config.passphrase_hash_path();
        let totp_path = passphrase_path.with_file_name("totp.secret");
        let setup_code = if !passphrase_path.exists() || !totp_path.exists() {
            let code = random_hex_8();
            eprintln!("============================================================");
            eprintln!("WEB UI SETUP CODE (one-time, expires after setup): {code}");
            eprintln!("Open /ui/setup in your browser to configure TOTP & passphrase.");
            eprintln!("============================================================");
            Some(code)
        } else {
            None
        };
        Self {
            storage,
            models,
            config,
            qdrant,
            sessions: Mutex::new(HashMap::new()),
            login_fail_limiter: RateLimiter::new_with_burst(LOGIN_FAIL_PER_MIN, LOGIN_FAIL_PER_MIN),
            totp_fail_limiter: RateLimiter::new_with_burst(LOGIN_FAIL_PER_MIN, LOGIN_FAIL_PER_MIN),
            setup_code: Mutex::new(setup_code),
            pending_totp_secret: Mutex::new(None),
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
        .route("/ui/setup", get(ui_setup_page).post(ui_setup_post))
        .route("/ui/login", get(ui_login_page).post(ui_login_post))
        .route("/ui/forgot", get(ui_forgot_page).post(ui_forgot_post))
        .route("/ui/logout", post(ui_logout_post))
        .route("/ui/api/me", get(api_me))
        .route("/ui/api/notes", get(api_list_notes))
        .route("/ui/api/search", get(api_search_notes))
        .route(
            "/ui/api/notes/{id}",
            get(api_get_note).post(api_update_note),
        )
        .route("/ui/api/notes/{id}/archive", post(api_archive_note))
        .route("/ui/api/notes/{id}/restore", post(api_restore_note))
        .route("/ui/api/notes/{id}/append", post(api_append_note))
        .route("/ui/api/notes/{id}/history", get(api_note_history))
        .route("/ui/api/notes/{id}/links", post(api_add_note_link))
        .route(
            "/ui/api/notes/{id}/links/{to_id}",
            axum::routing::delete(api_remove_note_link),
        )
        .route("/ui/api/notes/{id}/export", get(api_export_note))
        .route("/ui/api/import/preview", post(api_import_preview))
        .route("/ui/api/import/confirm", post(api_import_confirm))
        .route("/ui/api/import/cancel", post(api_import_cancel))
        .route("/ui/api/compact", post(api_compact_memory))
        .with_state(state)
}

fn random_hex_8() -> String {
    let mut bytes = [0u8; 4];
    rand::rng().fill_bytes(&mut bytes);
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(8);
    for b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0xf) as usize] as char);
    }
    out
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
    if state.config.web_no_auth {
        return Some((
            "no-auth".to_string(),
            SessionData {
                csrf_token: "no-auth".to_string(),
                expires_at: Instant::now() + Duration::from_secs(3600),
            },
        ));
    }
    let sid = extract_cookie(headers, SESSION_COOKIE_NAME)?;
    let now = Instant::now();
    let mut map = state.sessions.lock().ok()?;
    map.retain(|_, s| s.expires_at > now);
    map.get(sid).cloned().map(|s| (sid.to_string(), s))
}

fn verify_csrf(session: &SessionData, headers: &HeaderMap) -> bool {
    if session.csrf_token == "no-auth" {
        return true;
    }
    let provided = headers
        .get("x-csrf-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    !provided.is_empty() && provided == session.csrf_token
}

fn verify_preauth_csrf(headers: &HeaderMap) -> bool {
    let Some(cookie_val) = extract_cookie(headers, PREAUTH_CSRF_COOKIE) else {
        return false;
    };
    let provided = headers
        .get("x-csrf-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    !cookie_val.is_empty() && provided == cookie_val
}

fn preauth_csrf_html_response(html: String) -> Response {
    let token = random_hex_32();
    let cookie = format!("{PREAUTH_CSRF_COOKIE}={token}; SameSite=Lax; Path=/ui");
    let body = html.replace("__PREAUTH_CSRF__", &token);
    (StatusCode::OK, [(header::SET_COOKIE, cookie)], Html(body)).into_response()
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

fn is_setup_open(state: &WebUiState) -> bool {
    state
        .setup_code
        .lock()
        .map(|g| g.is_some())
        .unwrap_or(false)
}

async fn ui_index(State(state): State<Arc<WebUiState>>, headers: HeaderMap) -> Response {
    if !state.config.web_no_auth && is_setup_open(&state) {
        return Redirect::to("/ui/setup").into_response();
    }
    if get_session(&state, &headers).is_none() {
        return Redirect::to("/ui/login").into_response();
    }
    let banner = if state.config.web_no_auth {
        r#"<div id="loginOffBanner" style="background:#7f1d1d;color:#fecaca;padding:8px 16px;text-align:center;font-weight:700;font-size:13px;border-bottom:1px solid #991b1b;">LOGIN OFF — Local no-auth mode (WEB_NO_AUTH=1)</div>"#
    } else {
        ""
    };
    let mut resp = Html(APP_HTML.replace("__LOGIN_OFF_BANNER__", banner)).into_response();
    resp.headers_mut().insert(
        header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("private, max-age=60"),
    );
    resp
}

async fn ui_setup_page(State(state): State<Arc<WebUiState>>) -> Response {
    if !is_setup_open(&state) {
        return Redirect::to("/ui/login").into_response();
    }
    let secret = {
        let mut guard = state.pending_totp_secret.lock().unwrap();
        if let Some(s) = guard.as_ref() {
            s.clone()
        } else {
            let s = generate_totp_secret_base32();
            *guard = Some(s.clone());
            s
        }
    };
    let qr_b64 = totp_qr_base64(&secret, "arivu").unwrap_or_default();
    let html = SETUP_HTML
        .replace("__TOTP_QR_B64__", &qr_b64)
        .replace("__TOTP_SECRET__", &secret);
    preauth_csrf_html_response(html)
}

#[derive(Deserialize)]
struct SetupReq {
    setup_code: String,
    totp_code: String,
    passphrase: String,
}

async fn ui_setup_post(
    State(state): State<Arc<WebUiState>>,
    headers: HeaderMap,
    Json(body): Json<SetupReq>,
) -> Response {
    if !verify_preauth_csrf(&headers) {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "Invalid CSRF token" })),
        )
            .into_response();
    }
    let ip = client_ip_from(&headers, state.config.trust_proxy);
    let fail_key = format!("ui_setup_fail:{ip}");

    let expected_code = {
        let guard = state.setup_code.lock().unwrap();
        match guard.as_ref() {
            Some(c) => c.clone(),
            None => {
                return (
                    StatusCode::FORBIDDEN,
                    Json(serde_json::json!({ "error": "Setup is already completed." })),
                )
                    .into_response();
            }
        }
    };

    if body.setup_code.trim() != expected_code {
        if let Err(retry_after) = state.totp_fail_limiter.allow_with_retry(&fail_key) {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                [(header::RETRY_AFTER, retry_after.to_string())],
                Json(serde_json::json!({
                    "error": "Too many failed attempts. Please wait and try again.",
                    "retry_after": retry_after
                })),
            )
                .into_response();
        }
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Invalid one-time setup code" })),
        )
            .into_response();
    }

    let secret = {
        let guard = state.pending_totp_secret.lock().unwrap();
        match guard.as_ref() {
            Some(s) => s.clone(),
            None => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": "Reload /ui/setup to initialize TOTP" })),
                )
                    .into_response();
            }
        }
    };

    if !verify_totp_code(&secret, &body.totp_code) {
        if let Err(retry_after) = state.totp_fail_limiter.allow_with_retry(&fail_key) {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                [(header::RETRY_AFTER, retry_after.to_string())],
                Json(serde_json::json!({
                    "error": "Too many failed TOTP attempts. Please wait and try again.",
                    "retry_after": retry_after
                })),
            )
                .into_response();
        }
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Invalid 6-digit TOTP code" })),
        )
            .into_response();
    }

    if body.passphrase.len() < 6 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Passphrase must be at least 6 characters" })),
        )
            .into_response();
    }

    let phc = match hash_passphrase_argon2(&body.passphrase) {
        Ok(h) => h,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e })),
            )
                .into_response();
        }
    };

    let passphrase_path = state.config.passphrase_hash_path();
    let totp_path = passphrase_path.with_file_name("totp.secret");
    if let Err(e) = write_hash_file(&passphrase_path, &phc) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response();
    }
    if let Err(e) = write_totp_secret(&totp_path, &secret) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response();
    }

    // Close setup for good
    *state.setup_code.lock().unwrap() = None;
    *state.pending_totp_secret.lock().unwrap() = None;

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
    let cookie =
        format!("{SESSION_COOKIE_NAME}={sid}; HttpOnly; SameSite=Lax; Path=/ui; Max-Age=86400");
    (
        StatusCode::OK,
        [(header::SET_COOKIE, cookie)],
        Json(serde_json::json!({ "ok": true, "csrf_token": csrf })),
    )
        .into_response()
}

async fn ui_login_page(State(state): State<Arc<WebUiState>>, headers: HeaderMap) -> Response {
    if state.config.web_no_auth || is_setup_open(&state) {
        return Redirect::to("/ui").into_response();
    }
    if get_session(&state, &headers).is_some() {
        return Redirect::to("/ui").into_response();
    }
    preauth_csrf_html_response(LOGIN_HTML.to_string())
}

async fn ui_forgot_page(State(state): State<Arc<WebUiState>>) -> Response {
    if is_setup_open(&state) {
        return Redirect::to("/ui/setup").into_response();
    }
    preauth_csrf_html_response(FORGOT_HTML.to_string())
}

#[derive(Deserialize)]
struct ForgotReq {
    totp_code: String,
    new_passphrase: String,
}

async fn ui_forgot_post(
    State(state): State<Arc<WebUiState>>,
    headers: HeaderMap,
    Json(body): Json<ForgotReq>,
) -> Response {
    if !verify_preauth_csrf(&headers) {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "Invalid CSRF token" })),
        )
            .into_response();
    }
    let ip = client_ip_from(&headers, state.config.trust_proxy);
    let fail_key = format!("ui_forgot_fail:{ip}");
    let totp_path = state
        .config
        .passphrase_hash_path()
        .with_file_name("totp.secret");
    let secret = match load_totp_secret(&totp_path) {
        Ok(s) => s,
        Err(_) => {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(serde_json::json!({ "error": "TOTP is not configured." })),
            )
                .into_response();
        }
    };
    if !verify_totp_code(&secret, &body.totp_code) {
        if let Err(retry_after) = state.totp_fail_limiter.allow_with_retry(&fail_key) {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                [(header::RETRY_AFTER, retry_after.to_string())],
                Json(serde_json::json!({
                    "error": "Too many failed TOTP attempts. Please wait and try again.",
                    "retry_after": retry_after
                })),
            )
                .into_response();
        }
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Invalid 6-digit TOTP code" })),
        )
            .into_response();
    }
    if body.new_passphrase.len() < 6 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "New passphrase must be at least 6 characters" })),
        )
            .into_response();
    }
    let phc = match hash_passphrase_argon2(&body.new_passphrase) {
        Ok(h) => h,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e })),
            )
                .into_response();
        }
    };
    if let Err(e) = write_hash_file(&state.config.passphrase_hash_path(), &phc) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response();
    }
    // Invalidate all old sessions
    if let Ok(mut map) = state.sessions.lock() {
        map.clear();
    }
    (StatusCode::OK, Json(serde_json::json!({ "ok": true }))).into_response()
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
    if !verify_preauth_csrf(&headers) {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "Invalid CSRF token" })),
        )
            .into_response();
    }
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

    let cookie =
        format!("{SESSION_COOKIE_NAME}={sid}; HttpOnly; SameSite=Lax; Path=/ui; Max-Age=86400");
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
    offset: Option<usize>,
}

async fn api_list_notes(
    State(state): State<Arc<WebUiState>>,
    headers: HeaderMap,
    Query(q): Query<ListQuery>,
) -> Response {
    if get_session(&state, &headers).is_none() {
        return (StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
    }
    let limit = q.limit.unwrap_or(50).clamp(1, 200);
    let offset = q.offset.unwrap_or(0);
    let show_archived = q.archived.unwrap_or(0) == 1;
    let (notes, total) = match state
        .storage
        .list_notes_paginated(show_archived, offset, limit)
    {
        Ok(res) => res,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    };
    let mut items = Vec::with_capacity(notes.len());
    for n in notes {
        let rf = state
            .storage
            .get_note_row_fields("default", n.id)
            .unwrap_or_default();
        items.push(serde_json::json!({
            "id": n.id,
            "title": n.title,
            "tags": n.tags,
            "updated_at": n.updated_at,
            "status": if rf.work_status.is_empty() { "active" } else { rf.work_status.as_str() },
        }));
    }
    let has_more = offset + items.len() < total;
    Json(serde_json::json!({
        "notes": items,
        "total": total,
        "offset": offset,
        "limit": limit,
        "has_more": has_more,
    }))
    .into_response()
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
    let terms: Vec<String> = query_str
        .split_whitespace()
        .map(|s| {
            s.trim_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase()
        })
        .filter(|s| s.len() >= 2)
        .collect();
    let mut any_strong = false;
    let notes: Vec<_> = candidates
        .into_iter()
        .map(|c| {
            let matching_lines: Vec<String> = c
                .content
                .lines()
                .filter(|line| {
                    let low = line.to_lowercase();
                    !terms.is_empty() && terms.iter().any(|t| low.contains(t))
                })
                .take(3)
                .map(|l| l.trim().chars().take(160).collect())
                .collect();
            let title_low = c.title.to_lowercase();
            let title_hit = !terms.is_empty() && terms.iter().any(|t| title_low.contains(t));
            if !matching_lines.is_empty() || title_hit {
                any_strong = true;
            }
            serde_json::json!({
                "id": c.note_id,
                "title": c.title,
                "snippet": c.content.chars().take(180).collect::<String>(),
                "matching_lines": matching_lines,
            })
        })
        .collect();
    let no_match = notes.is_empty() || (!terms.is_empty() && !any_strong);
    Json(serde_json::json!({ "notes": notes, "no_match": no_match })).into_response()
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
    let links = state.storage.get_note_links(id).unwrap_or_default();
    let aliases = state
        .storage
        .get_note_aliases("default", &detail.title)
        .unwrap_or_default();
    let history_count = state.storage.history_count(id).unwrap_or(0);
    Json(serde_json::json!({
        "id": detail.id,
        "title": detail.title,
        "body": detail.markdown,
        "tags": detail.tags,
        "created_at": detail.created_at,
        "updated_at": detail.updated_at,
        "status": if rf.work_status.is_empty() { "active" } else { rf.work_status.as_str() },
        "next_step": rf.next_step,
        "work_status": if rf.work_status.is_empty() { "active" } else { rf.work_status.as_str() },
        "needs_review": rf.needs_review,
        "created_by": rf.created_by,
        "updated_by": rf.updated_by,
        "aliases": aliases,
        "links": links,
        "history_count": history_count,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct UpdateNoteReq {
    title: String,
    body: String,
    status: Option<String>,
    next_step: Option<String>,
    work_status: Option<String>,
    needs_review: Option<bool>,
    created_by: Option<String>,
    updated_by: Option<String>,
    aliases: Option<Vec<String>>,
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
        section: masked_title.clone(),
        content: masked_body.clone(),
        summary: String::new(),
        fts_content: masked_body.clone(),
        token_count: masked_body.split_whitespace().count(),
        embedding: emb,
    }];
    match state.storage.update_note(id, &masked_body, &chunks) {
        Ok(_) => {
            let ws = req.work_status.as_deref().or(req.status.as_deref());
            if req.next_step.is_some()
                || ws.is_some()
                || req.needs_review.is_some()
                || req.created_by.is_some()
                || req.updated_by.is_some()
            {
                let _ = state.storage.update_note_row_fields(
                    "default",
                    id,
                    req.next_step.as_deref(),
                    ws,
                    req.needs_review,
                    req.created_by.as_deref(),
                    req.updated_by.as_deref(),
                );
            }
            if let Some(aliases) = req.aliases {
                let _ = state
                    .storage
                    .upsert_lookup_words("default", &masked_title, &aliases, id);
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

async fn api_restore_note(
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
        Some("active"),
        None,
        None,
        None,
    ) {
        Ok(_) => Json(serde_json::json!({ "ok": true, "status": "active" })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    }
}

#[derive(Deserialize)]
struct AppendNoteReq {
    text: String,
}

async fn api_append_note(
    State(state): State<Arc<WebUiState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(req): Json<AppendNoteReq>,
) -> Response {
    let Some((_, session)) = get_session(&state, &headers) else {
        return (StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
    };
    if !verify_csrf(&session, &headers) {
        return (StatusCode::FORBIDDEN, "Invalid CSRF token").into_response();
    }
    let detail = match state.storage.get_note(id, None) {
        Ok(Some(d)) => d,
        Ok(None) => return (StatusCode::NOT_FOUND, "Note not found").into_response(),
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    };
    let masked_add = mask_secrets(&req.text).map(|r| r.text).unwrap_or(req.text);
    let new_body = if detail.markdown.trim().is_empty() {
        masked_add
    } else {
        format!("{}\n\n{}", detail.markdown.trim_end(), masked_add)
    };
    let emb = state
        .models
        .embed_query(&format!("{}\n{}", detail.title, new_body))
        .await
        .unwrap_or_else(|_| vec![0.0; state.models.vector_dim]);
    let chunks = vec![NewChunk {
        section: detail.title,
        content: new_body.clone(),
        summary: String::new(),
        fts_content: new_body.clone(),
        token_count: new_body.split_whitespace().count(),
        embedding: emb,
    }];
    match state.storage.update_note(id, &new_body, &chunks) {
        Ok(_) => Json(serde_json::json!({ "ok": true, "body": new_body })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    }
}

async fn api_note_history(
    State(state): State<Arc<WebUiState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if get_session(&state, &headers).is_none() {
        return (StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
    }
    match state.storage.get_note_history(id, 20) {
        Ok(rows) => {
            let items: Vec<_> = rows
                .into_iter()
                .map(|(hid, title, saved_at, md)| {
                    serde_json::json!({
                        "id": hid,
                        "title": title,
                        "saved_at": saved_at,
                        "snippet": md.chars().take(160).collect::<String>(),
                    })
                })
                .collect();
            Json(serde_json::json!({ "history": items })).into_response()
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    }
}

#[derive(Deserialize)]
struct AddLinkReq {
    to_note_id: i64,
    kind: Option<String>,
}

async fn api_add_note_link(
    State(state): State<Arc<WebUiState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(req): Json<AddLinkReq>,
) -> Response {
    let Some((_, session)) = get_session(&state, &headers) else {
        return (StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
    };
    if !verify_csrf(&session, &headers) {
        return (StatusCode::FORBIDDEN, "Invalid CSRF token").into_response();
    }
    let kind = req.kind.unwrap_or_else(|| "related".to_string());
    match state
        .storage
        .upsert_manual_links(id, &[(req.to_note_id, kind)])
    {
        Ok(_) => Json(serde_json::json!({ "ok": true })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    }
}

async fn api_remove_note_link(
    State(state): State<Arc<WebUiState>>,
    headers: HeaderMap,
    Path((id, to_id)): Path<(i64, i64)>,
) -> Response {
    let Some((_, session)) = get_session(&state, &headers) else {
        return (StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
    };
    if !verify_csrf(&session, &headers) {
        return (StatusCode::FORBIDDEN, "Invalid CSRF token").into_response();
    }
    match state.storage.remove_note_link(id, to_id) {
        Ok(removed) => Json(serde_json::json!({ "ok": true, "removed": removed })).into_response(),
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
                extracted_chunks.push((String::new(), text));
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

    let mut existing_titles: std::collections::HashSet<String> = state
        .storage
        .recent_notes(500)
        .unwrap_or_default()
        .into_iter()
        .map(|n| n.title.to_ascii_lowercase())
        .collect();

    let mut items = Vec::new();
    let mut idx = 0usize;
    for (source_name, raw_text) in extracted_chunks {
        let src_opt = if source_name.trim().is_empty() {
            None
        } else {
            Some(source_name.as_str())
        };
        for (raw_title, raw_body) in split_topics(&source_name, &raw_text) {
            let masked_raw_body =
                mask_secrets(&raw_body).unwrap_or_else(|_| crate::secrets::MaskResult {
                    text: raw_body.clone(),
                    masked_count: 0,
                    masked_types: vec![],
                });
            let cleaned_body =
                crate::webui_rag::clean_chat_noise_and_repeats(&masked_raw_body.text);
            if cleaned_body.trim().is_empty() {
                continue;
            }
            let (auto_title, suggestions) =
                suggest_titles(src_opt, &raw_title, &cleaned_body, &mut existing_titles);
            let masked_title =
                mask_secrets(&auto_title).unwrap_or_else(|_| crate::secrets::MaskResult {
                    text: auto_title.clone(),
                    masked_count: 0,
                    masked_types: vec![],
                });
            let masked_count = masked_title.masked_count + masked_raw_body.masked_count;

            let mut ek = crate::webui_rag::extract_knowledge(&masked_title.text, &cleaned_body);

            let (mut status, mut existing_id, mut existing_title) =
                classify_against_storage(&state.storage, &masked_title.text, &cleaned_body);

            // Embedder + reranker matching against existing notes
            let mut related_note_ids: Vec<i64> = Vec::new();
            if let Ok(emb) = state
                .models
                .embed_query(&format!("{}\n{}", masked_title.text, ek.summary))
                .await
                && let Ok(hits) = state.storage.search_candidates(&masked_title.text, &emb, 5)
            {
                let mut docs: Vec<String> = Vec::new();
                let mut hit_meta: Vec<(i64, String, String)> = Vec::new();
                for h in hits {
                    if let Ok(Some(n)) = state.storage.get_note(h.note_id, None) {
                        docs.push(format!("{}\n{}", n.title, n.markdown));
                        hit_meta.push((n.id, n.title, n.markdown));
                    }
                }
                if !docs.is_empty()
                    && let Ok(reranked) = state
                        .models
                        .rerank(masked_title.text.clone(), docs, 3)
                        .await
                {
                    for rr in reranked {
                        if let Some((nid, ntitle, _nbody)) = hit_meta.get(rr.index) {
                            if existing_id.is_none() && rr.score > 0.5 && status == "new" {
                                status = "conflict".to_string();
                                existing_id = Some(*nid);
                                existing_title = Some(ntitle.clone());
                            } else if Some(*nid) != existing_id && rr.score > 0.25 {
                                related_note_ids.push(*nid);
                            }
                        }
                    }
                }
            }

            if let Some(eid) = existing_id
                && let Ok(Some(existing_note)) = state.storage.get_note(eid, None)
            {
                let changes =
                    crate::webui_rag::detect_fact_changes(&existing_note.markdown, &cleaned_body);
                if !changes.is_empty() {
                    ek.change_log = changes;
                    if status == "new" {
                        status = "update".to_string();
                    }
                }
            }

            let formatted_body = crate::webui_rag::format_structured_note(&ek);
            let mut tags = vec!["imported".to_string()];
            for kw in &ek.keywords {
                if !tags.contains(kw) {
                    tags.push(kw.clone());
                }
            }

            let default_action = match status.as_str() {
                "duplicate" => "skip",
                "conflict" | "update" => "update",
                _ => "new",
            }
            .to_string();
            items.push(StagedItem {
                index: idx,
                title: masked_title.text,
                suggestions,
                body: formatted_body,
                tags,
                status,
                action: default_action,
                existing_note_id: existing_id,
                existing_title,
                masked_secrets_count: masked_count,
                summary: ek.summary,
                keywords: ek.keywords,
                change_log: ek.change_log,
                related_note_ids,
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
struct ConfirmItemOverride {
    index: usize,
    title: Option<String>,
    action: Option<String>, // "new" | "update" | "skip"
}

#[derive(Deserialize)]
struct ConfirmImportReq {
    staging_id: String,
    selected_indices: Option<Vec<usize>>,
    items: Option<Vec<ConfirmItemOverride>>,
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

    let mut overrides: HashMap<usize, (Option<String>, Option<String>)> = HashMap::new();
    if let Some(ov_list) = req.items {
        for ov in ov_list {
            overrides.insert(ov.index, (ov.title, ov.action));
        }
    }

    let mut saved_ids = Vec::new();
    for item in staged.items {
        let (ov_title, ov_action) = overrides.remove(&item.index).unwrap_or((None, None));
        let action = ov_action.unwrap_or_else(|| {
            if let Some(sel) = &req.selected_indices
                && !sel.contains(&item.index)
            {
                return "skip".to_string();
            }
            item.action.clone()
        });
        if action == "skip" {
            continue;
        }
        let raw_title = ov_title
            .filter(|t| !t.trim().is_empty())
            .unwrap_or(item.title);
        let title = mask_secrets(&raw_title)
            .map(|r| r.text)
            .unwrap_or(raw_title);
        let body = mask_secrets(&item.body)
            .map(|r| r.text)
            .unwrap_or(item.body);
        let chunks = match state
            .models
            .chunk_and_embed(title.clone(), body.clone())
            .await
        {
            Ok(pieces) if !pieces.is_empty() => pieces
                .into_iter()
                .map(|(p, emb)| NewChunk {
                    section: p.section,
                    content: p.content.clone(),
                    summary: item.summary.clone(),
                    fts_content: p.content,
                    token_count: p.token_count,
                    embedding: emb,
                })
                .collect(),
            _ => {
                let emb = state
                    .models
                    .embed_query(&format!("{title}\n{body}"))
                    .await
                    .unwrap_or_else(|_| vec![0.0; state.models.vector_dim]);
                vec![NewChunk {
                    section: title.clone(),
                    content: body.clone(),
                    summary: item.summary.clone(),
                    fts_content: body.clone(),
                    token_count: body.split_whitespace().count(),
                    embedding: emb,
                }]
            }
        };
        if action == "update"
            && let Some(existing_id) = item.existing_note_id
            && state
                .storage
                .update_note(existing_id, &body, &chunks)
                .is_ok()
        {
            if !item.related_note_ids.is_empty() {
                let links: Vec<(i64, String)> = item
                    .related_note_ids
                    .iter()
                    .map(|&rid| (rid, "related".to_string()))
                    .collect();
                let _ = state.storage.upsert_manual_links(existing_id, &links);
            }
            saved_ids.push(existing_id);
            continue;
        }
        if let Ok(sr) = state
            .storage
            .save_note(&title, "note", &item.tags, &body, &chunks)
        {
            if !item.related_note_ids.is_empty() {
                let links: Vec<(i64, String)> = item
                    .related_note_ids
                    .iter()
                    .map(|&rid| (rid, "related".to_string()))
                    .collect();
                let _ = state.storage.upsert_manual_links(sr.id, &links);
            }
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

#[derive(Deserialize)]
struct CompactMemoryReq {
    size: Option<String>, // "1500" | "5000" | "custom"
    custom_chars: Option<usize>,
    note_ids: Option<Vec<i64>>,
    query: Option<String>,
}

async fn api_compact_memory(
    State(state): State<Arc<WebUiState>>,
    headers: HeaderMap,
    Json(req): Json<CompactMemoryReq>,
) -> Response {
    let Some((_, session)) = get_session(&state, &headers) else {
        return (StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
    };
    if !verify_csrf(&session, &headers) {
        return (StatusCode::FORBIDDEN, "Invalid CSRF token").into_response();
    }

    let target_chars = match req.size.as_deref() {
        Some("1500") => 1500,
        Some("5000") => 5000,
        Some("custom") => req.custom_chars.unwrap_or(2500),
        _ => req.custom_chars.unwrap_or(1500),
    }
    .clamp(200, 50_000);

    let mut notes_data: Vec<(i64, String, String)> = Vec::new();
    if let Some(ids) = &req.note_ids
        && !ids.is_empty()
    {
        for &id in ids {
            if let Ok(Some(n)) = state.storage.get_note(id, None) {
                notes_data.push((n.id, n.title, n.markdown));
            }
        }
    } else if let Some(q) = req.query.as_deref().filter(|s| !s.trim().is_empty()) {
        if let Ok(emb) = state.models.embed_query(q).await
            && let Ok(hits) = state.storage.search_candidates(q, &emb, 12)
        {
            for h in hits {
                if let Ok(Some(n)) = state.storage.get_note(h.note_id, None)
                    && !notes_data.iter().any(|(id, _, _)| *id == n.id)
                {
                    notes_data.push((n.id, n.title, n.markdown));
                }
            }
        }
        if notes_data.is_empty()
            && let Ok(recent) = state.storage.recent_notes(20)
        {
            let ql = q.to_ascii_lowercase();
            for s in recent {
                if let Ok(Some(n)) = state.storage.get_note(s.id, None)
                    && (n.title.to_ascii_lowercase().contains(&ql)
                        || n.markdown.to_ascii_lowercase().contains(&ql))
                {
                    notes_data.push((n.id, n.title, n.markdown));
                }
            }
        }
    } else if let Ok(recent) = state.storage.recent_notes(15) {
        for s in recent {
            if let Ok(Some(n)) = state.storage.get_note(s.id, None) {
                notes_data.push((n.id, n.title, n.markdown));
            }
        }
    }

    let source_note_ids: Vec<i64> = notes_data.iter().map(|(id, _, _)| *id).collect();
    let (compacted, dropped_repeats) =
        crate::webui_rag::compact_notes(&notes_data, target_chars, req.query.as_deref());
    let char_count = compacted.len();

    Json(serde_json::json!({
        "ok": true,
        "compacted": compacted,
        "char_count": char_count,
        "target_chars": target_chars,
        "source_note_ids": source_note_ids,
        "dropped_repeats": dropped_repeats
    }))
    .into_response()
}

fn extract_scanned_pdf(
    pdf_path: &std::path::Path,
    temp_dir: &std::path::Path,
) -> Result<String, String> {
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
        if let Ok(text) =
            run_cli_extractor("tesseract", &[page.to_string_lossy().as_ref(), "stdout"])
            && !text.trim().is_empty()
        {
            if !combined.is_empty() {
                combined.push_str("\n\n");
            }
            combined.push_str(text.trim());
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
    let out = std::process::Command::new(bin).args(args).output().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            match bin {
                "tesseract" => "OCR unavailable: 'tesseract' is not installed. Install tesseract-ocr (e.g. sudo apt-get install tesseract-ocr) to extract text from images or scanned PDFs.".to_string(),
                "pdftotext" | "pdftoppm" => format!("PDF extraction unavailable: '{bin}' is not installed. Install poppler-utils (e.g. sudo apt-get install poppler-utils) to extract text from PDFs."),
                _ => format!("{bin} not installed or not in PATH ({e})"),
            }
        } else {
            format!("{bin} failed to start ({e})")
        }
    })?;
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

fn make_unique_title(base: &str, existing_titles: &std::collections::HashSet<String>) -> String {
    let clean = base.trim();
    let clean = if clean.is_empty() || clean.eq_ignore_ascii_case("Pasted Note") {
        "Imported Note"
    } else {
        clean
    };
    if !existing_titles.contains(&clean.to_ascii_lowercase()) {
        return clean.to_string();
    }
    for n in 2..=999 {
        let candidate = format!("{clean} ({n})");
        if !existing_titles.contains(&candidate.to_ascii_lowercase()) {
            return candidate;
        }
    }
    format!("{clean} ({})", random_hex_32())
}

fn suggest_titles(
    source_name: Option<&str>,
    raw_title: &str,
    body: &str,
    existing_titles: &mut std::collections::HashSet<String>,
) -> (String, Vec<String>) {
    let mut candidates: Vec<String> = Vec::new();
    let rt = raw_title.trim();
    if !rt.is_empty() && !rt.eq_ignore_ascii_case("Pasted Note") {
        candidates.push(rt.to_string());
    }
    for line in body.lines() {
        let t = line.trim();
        if let Some(h) = t
            .strip_prefix("### ")
            .or_else(|| t.strip_prefix("## "))
            .or_else(|| t.strip_prefix("# "))
        {
            let h = h.trim();
            if !h.is_empty() && !h.eq_ignore_ascii_case("Pasted Note") {
                candidates.push(h.chars().take(80).collect());
                break;
            }
        }
    }
    for line in body.lines() {
        let t = line
            .trim()
            .trim_start_matches('#')
            .trim_start_matches('-')
            .trim_start_matches('*')
            .trim();
        if !t.is_empty() && !t.eq_ignore_ascii_case("Pasted Note") {
            let snippet: String = t.chars().take(60).collect();
            candidates.push(snippet);
            break;
        }
    }
    if let Some(src) = source_name {
        let stem = src.rsplit_once('.').map(|(s, _)| s).unwrap_or(src).trim();
        if !stem.is_empty() && !stem.eq_ignore_ascii_case("Pasted Note") {
            candidates.push(stem.chars().take(80).collect());
        }
    }
    candidates.push("Imported Note".to_string());

    let mut unique_suggestions: Vec<String> = Vec::new();
    let mut seen_lower: std::collections::HashSet<String> = std::collections::HashSet::new();
    for cand in candidates {
        let u = make_unique_title(&cand, existing_titles);
        let key = u.to_ascii_lowercase();
        if seen_lower.insert(key) {
            unique_suggestions.push(u);
            if unique_suggestions.len() >= 3 {
                break;
            }
        }
    }
    let primary = unique_suggestions
        .first()
        .cloned()
        .unwrap_or_else(|| make_unique_title("Imported Note", existing_titles));
    existing_titles.insert(primary.to_ascii_lowercase());
    (primary, unique_suggestions)
}

fn classify_against_storage(
    storage: &Storage,
    title: &str,
    body: &str,
) -> (String, Option<i64>, Option<String>) {
    let trimmed_body = body.trim();
    if let Ok(recent) = storage.recent_notes(200) {
        // 1. Content-based duplicate detection (independent of title)
        for n in &recent {
            if let Ok(Some(detail)) = storage.get_note(n.id, None)
                && detail.markdown.trim() == trimmed_body
            {
                return ("duplicate".to_string(), Some(n.id), Some(n.title.clone()));
            }
        }
        // 2. Title-based conflict detection (same title, different content)
        for n in recent {
            if n.title.eq_ignore_ascii_case(title.trim()) {
                return ("conflict".to_string(), Some(n.id), Some(n.title));
            }
        }
    }
    ("new".to_string(), None, None)
}

const LOGIN_HTML: &str = r#"<!doctype html>
<html lang="en">
<head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Arivu — Sign In</title>
<style>
:root{--bg:#f4f1ea;--surface:#ffffff;--ink:#111111;--muted:#52525b;--accent:#ff5a36;--accent-ink:#111111;--warn:#ffd43b;--err:#dc2626;--border:3px solid #111111;--shadow:5px 5px 0 #111111;--font-sans:ui-sans-serif,system-ui,-apple-system,sans-serif}
*{box-sizing:border-box}
html,body{margin:0;padding:0;overflow-x:clip;background:var(--bg);color:var(--ink);font-family:var(--font-sans);line-height:1.45}
.wrap{max-width:440px;margin:56px auto;padding:0 16px}
.card{background:var(--surface);border:var(--border);box-shadow:var(--shadow);padding:24px}
.brand{display:inline-block;background:var(--warn);border:var(--border);padding:4px 10px;font-weight:800;font-size:13px;margin-bottom:14px}
h1{margin:0 0 6px;font-size:26px;font-weight:900}
p.sub{margin:0 0 18px;color:var(--muted);font-size:14px}
label{display:block;font-weight:700;font-size:13px;margin:12px 0 6px}
input{width:100%;padding:11px 12px;border:var(--border);background:var(--surface);color:var(--ink);font-size:15px}
input:focus-visible,button:focus-visible,a:focus-visible{outline:3px solid var(--accent);outline-offset:2px}
button{width:100%;margin-top:16px;padding:12px 16px;border:var(--border);background:var(--accent);color:var(--accent-ink);font-weight:800;font-size:15px;cursor:pointer;box-shadow:3px 3px 0 #111111}
.links{margin-top:16px;font-size:13px;font-weight:700}
.links a{color:var(--ink);text-decoration:underline;text-decoration-thickness:2px}
.err{color:var(--err);margin-top:12px;font-size:13px;font-weight:700;min-height:18px}
@media (max-width:480px){.wrap{margin:24px auto}.card{padding:18px}}
</style></head>
<body>
<main class="wrap">
<div class="card">
  <span class="brand">ARIVU</span>
  <h1>Sign in</h1>
  <p class="sub">Enter your Web UI passphrase for a 24-hour session.</p>
  <form id="f">
    <label for="p">Passphrase</label>
    <input id="p" type="password" placeholder="Enter passphrase" required autofocus />
    <button type="submit">Sign In</button>
    <div id="err" class="err" role="alert"></div>
  </form>
  <div class="links"><a href="/ui/forgot">Forgot passphrase? Reset with TOTP</a></div>
</div>
</main>
<script>
const CSRF = '__PREAUTH_CSRF__';
document.getElementById('f').onsubmit = async (e) => {
  e.preventDefault();
  document.getElementById('err').textContent = '';
  const r = await fetch('/ui/login', {
    method: 'POST',
    headers: {'Content-Type': 'application/json', 'X-CSRF-Token': CSRF},
    body: JSON.stringify({passphrase: document.getElementById('p').value})
  });
  if (r.ok) { location.href = '/ui'; return; }
  const j = await r.json().catch(() => ({}));
  document.getElementById('err').textContent = j.error || 'Sign in failed';
};
</script>
</body></html>"#;

const SETUP_HTML: &str = r#"<!doctype html>
<html lang="en">
<head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Arivu — First-Time Setup</title>
<style>
:root{--bg:#f4f1ea;--surface:#ffffff;--ink:#111111;--muted:#52525b;--accent:#ff5a36;--accent-ink:#111111;--warn:#ffd43b;--err:#dc2626;--border:3px solid #111111;--shadow:5px 5px 0 #111111;--font-sans:ui-sans-serif,system-ui,-apple-system,sans-serif;--font-mono:ui-monospace,SFMono-Regular,Menlo,monospace}
*{box-sizing:border-box}
html,body{margin:0;padding:0;overflow-x:clip;background:var(--bg);color:var(--ink);font-family:var(--font-sans);line-height:1.45}
.wrap{max-width:480px;margin:36px auto;padding:0 16px}
.card{background:var(--surface);border:var(--border);box-shadow:var(--shadow);padding:24px}
.brand{display:inline-block;background:var(--warn);border:var(--border);padding:4px 10px;font-weight:800;font-size:13px;margin-bottom:14px}
h1{margin:0 0 6px;font-size:26px;font-weight:900}
p.sub{margin:0 0 16px;color:var(--muted);font-size:14px}
label{display:block;font-weight:700;font-size:13px;margin:14px 0 6px}
input{width:100%;padding:11px 12px;border:var(--border);background:var(--surface);color:var(--ink);font-size:15px}
input:focus-visible,button:focus-visible{outline:3px solid var(--accent);outline-offset:2px}
button{width:100%;margin-top:18px;padding:12px 16px;border:var(--border);background:var(--accent);color:var(--accent-ink);font-weight:800;font-size:15px;cursor:pointer;box-shadow:3px 3px 0 #111111}
.qr-box{border:var(--border);background:#fff;padding:10px;display:inline-block;margin:8px 0}
.qr-box img{display:block;width:176px;height:176px}
.secret{font-family:var(--font-mono);font-size:12px;background:var(--bg);border:2px solid #111;padding:8px;word-break:break-all;margin-top:6px}
.err{color:var(--err);margin-top:12px;font-size:13px;font-weight:700;min-height:18px}
@media (max-width:480px){.wrap{margin:20px auto}.card{padding:18px}}
</style></head>
<body>
<main class="wrap">
<div class="card">
  <span class="brand">ARIVU SETUP</span>
  <h1>Secure your Web UI</h1>
  <p class="sub">Enter the one-time setup code from your server terminal, scan the TOTP QR code, and choose a passphrase. This page closes permanently once completed.</p>
  <div class="qr-box"><img src="data:image/png;base64,__TOTP_QR_B64__" alt="TOTP QR Code" /></div>
  <div class="secret">Manual secret: __TOTP_SECRET__</div>
  <form id="f">
    <label for="sc">One-Time Setup Code</label>
    <input id="sc" type="text" placeholder="8-character code from terminal" required autofocus />
    <label for="tc">6-Digit TOTP Code</label>
    <input id="tc" type="text" inputmode="numeric" pattern="[0-9]{6}" placeholder="123456" required />
    <label for="pw">New Passphrase (min 6 chars)</label>
    <input id="pw" type="password" minlength="6" placeholder="Choose a strong passphrase" required />
    <button type="submit">Complete Setup</button>
    <div id="err" class="err" role="alert"></div>
  </form>
</div>
</main>
<script>
const CSRF = '__PREAUTH_CSRF__';
document.getElementById('f').onsubmit = async (e) => {
  e.preventDefault();
  document.getElementById('err').textContent = '';
  const r = await fetch('/ui/setup', {
    method: 'POST',
    headers: {'Content-Type': 'application/json', 'X-CSRF-Token': CSRF},
    body: JSON.stringify({
      setup_code: document.getElementById('sc').value.trim(),
      totp_code: document.getElementById('tc').value.trim(),
      passphrase: document.getElementById('pw').value
    })
  });
  if (r.ok) { location.href = '/ui'; return; }
  const j = await r.json().catch(() => ({}));
  document.getElementById('err').textContent = j.error || 'Setup failed';
};
</script>
</body></html>"#;

const FORGOT_HTML: &str = r#"<!doctype html>
<html lang="en">
<head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Arivu — Reset Passphrase</title>
<style>
:root{--bg:#f4f1ea;--surface:#ffffff;--ink:#111111;--muted:#52525b;--accent:#ff5a36;--accent-ink:#111111;--warn:#ffd43b;--err:#dc2626;--ok:#15803d;--border:3px solid #111111;--shadow:5px 5px 0 #111111;--font-sans:ui-sans-serif,system-ui,-apple-system,sans-serif}
*{box-sizing:border-box}
html,body{margin:0;padding:0;overflow-x:clip;background:var(--bg);color:var(--ink);font-family:var(--font-sans);line-height:1.45}
.wrap{max-width:440px;margin:56px auto;padding:0 16px}
.card{background:var(--surface);border:var(--border);box-shadow:var(--shadow);padding:24px}
.brand{display:inline-block;background:var(--warn);border:var(--border);padding:4px 10px;font-weight:800;font-size:13px;margin-bottom:14px}
h1{margin:0 0 6px;font-size:26px;font-weight:900}
p.sub{margin:0 0 18px;color:var(--muted);font-size:14px}
label{display:block;font-weight:700;font-size:13px;margin:12px 0 6px}
input{width:100%;padding:11px 12px;border:var(--border);background:var(--surface);color:var(--ink);font-size:15px}
input:focus-visible,button:focus-visible,a:focus-visible{outline:3px solid var(--accent);outline-offset:2px}
button{width:100%;margin-top:16px;padding:12px 16px;border:var(--border);background:var(--accent);color:var(--accent-ink);font-weight:800;font-size:15px;cursor:pointer;box-shadow:3px 3px 0 #111111}
.links{margin-top:16px;font-size:13px;font-weight:700}
.links a{color:var(--ink);text-decoration:underline;text-decoration-thickness:2px}
.err{color:var(--err);margin-top:12px;font-size:13px;font-weight:700;min-height:18px}
.ok{color:var(--ok);margin-top:12px;font-size:13px;font-weight:700}
@media (max-width:480px){.wrap{margin:24px auto}.card{padding:18px}}
</style></head>
<body>
<main class="wrap">
<div class="card">
  <span class="brand">ARIVU</span>
  <h1>Reset passphrase</h1>
  <p class="sub">Verify your 6-digit TOTP code to set a new passphrase. All existing sessions will be signed out.</p>
  <form id="f">
    <label for="tc">6-Digit TOTP Code</label>
    <input id="tc" type="text" inputmode="numeric" pattern="[0-9]{6}" placeholder="123456" required autofocus />
    <label for="pw">New Passphrase (min 6 chars)</label>
    <input id="pw" type="password" minlength="6" placeholder="Enter new passphrase" required />
    <button type="submit">Reset Passphrase</button>
    <div id="err" class="err" role="alert"></div>
    <div id="ok" class="ok"></div>
  </form>
  <div class="links"><a href="/ui/login">Back to Sign In</a></div>
</div>
</main>
<script>
const CSRF = '__PREAUTH_CSRF__';
document.getElementById('f').onsubmit = async (e) => {
  e.preventDefault();
  document.getElementById('err').textContent = '';
  document.getElementById('ok').textContent = '';
  const r = await fetch('/ui/forgot', {
    method: 'POST',
    headers: {'Content-Type': 'application/json', 'X-CSRF-Token': CSRF},
    body: JSON.stringify({
      totp_code: document.getElementById('tc').value.trim(),
      new_passphrase: document.getElementById('pw').value
    })
  });
  if (r.ok) {
    document.getElementById('ok').textContent = 'Passphrase updated. Redirecting to sign in...';
    setTimeout(() => { location.href = '/ui/login'; }, 900);
    return;
  }
  const j = await r.json().catch(() => ({}));
  document.getElementById('err').textContent = j.error || 'Reset failed';
};
</script>
</body></html>"#;

const APP_HTML: &str = r#"<!doctype html>
<html lang="en">
<head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Arivu Knowledge Base</title>
<style>
:root{
  --bg:#f4f1ea;
  --surface:#ffffff;
  --ink:#111111;
  --muted:#52525b;
  --accent:#ff5a36;
  --warn:#ffd43b;
  --border:3px solid #111111;
  --shadow:4px 4px 0 #111111;
  --font-sans:ui-sans-serif,system-ui,-apple-system,sans-serif;
}
*{box-sizing:border-box}
html,body{margin:0;padding:0;overflow-x:clip;background:var(--bg);color:var(--ink);font-family:var(--font-sans);line-height:1.45}
body{max-width:1040px;margin:24px auto;padding:0 16px}
header{display:flex;justify-content:space-between;align-items:center;gap:12px;flex-wrap:wrap;margin-bottom:20px;padding-bottom:14px;border-bottom:var(--border)}
header h2{margin:0;font-size:24px;font-weight:900;background:var(--warn);border:var(--border);padding:6px 12px;box-shadow:3px 3px 0 #111111}
.row{display:flex;gap:10px;flex-wrap:wrap;align-items:center}
.card{background:var(--surface);padding:18px;border:var(--border);box-shadow:var(--shadow);margin-bottom:18px}
input,textarea,select,button{padding:10px 12px;border:var(--border);background:var(--surface);color:var(--ink);font-family:var(--font-sans);font-size:14px}
input:focus-visible,textarea:focus-visible,select:focus-visible,button:focus-visible{outline:3px solid var(--accent);outline-offset:2px}
button{background:var(--accent);color:#111111;cursor:pointer;font-weight:800;box-shadow:3px 3px 0 #111111}
button.sec{background:var(--surface);color:var(--ink)}
.note{padding:12px;border-bottom:2px solid #111111;cursor:pointer}
.note:last-child{border-bottom:none}
.note:hover{background:var(--warn)}
@media (max-width:640px){
  body{margin:14px auto;padding:0 10px}
  header h2{font-size:20px}
  .row{width:100%}
  .row button,.row input,.row select,.card{flex:1 1 auto;min-width:0 !important;max-width:100%}
  .card{width:100%;padding:12px}
}
</style></head>
<body>
__LOGIN_OFF_BANNER__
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
    <div class="row" id="pager" style="margin-top:10px;justify-content:space-between">
      <button class="sec" id="prevBtn" onclick="prevPage()">Prev</button>
      <span id="pageInfo" style="font-size:13px"></span>
      <button class="sec" id="nextBtn" onclick="nextPage()">Next</button>
    </div>
  </div>
  <div class="card" style="flex:1;min-width:320px" id="detail">
    <h3>Select a note</h3>
  </div>
</div>

<script>
let CSRF = '';
let currentNoteId = null;
let currentArchived = 0;
let currentOffset = 0;
const PAGE_LIMIT = 50;
let lastTotal = 0;

async function init() {
  const r = await fetch('/ui/api/me');
  if (!r.ok) { location.href = '/ui/login'; return; }
  const j = await r.json();
  CSRF = j.csrf_token;
  loadNotes(0, 0);
}

async function logout() {
  await fetch('/ui/logout', { method: 'POST', headers: {'X-CSRF-Token': CSRF} });
  location.href = '/ui/login';
}

async function loadNotes(archived, offset) {
  currentArchived = archived ? 1 : 0;
  currentOffset = offset || 0;
  const r = await fetch('/ui/api/notes?archived=' + currentArchived + '&limit=' + PAGE_LIMIT + '&offset=' + currentOffset);
  const j = await r.json();
  lastTotal = j.total || 0;
  renderList(j.notes || [], false);
  const start = lastTotal === 0 ? 0 : currentOffset + 1;
  const end = Math.min(currentOffset + (j.notes || []).length, lastTotal);
  document.getElementById('pageInfo').textContent = start + '-' + end + ' of ' + lastTotal;
  document.getElementById('prevBtn').disabled = currentOffset <= 0;
  document.getElementById('nextBtn').disabled = !j.has_more;
}

function prevPage() {
  if (currentOffset > 0) loadNotes(currentArchived, Math.max(0, currentOffset - PAGE_LIMIT));
}

function nextPage() {
  if (currentOffset + PAGE_LIMIT < lastTotal) loadNotes(currentArchived, currentOffset + PAGE_LIMIT);
}

async function searchNotes() {
  const q = document.getElementById('q').value;
  const r = await fetch('/ui/api/search?q=' + encodeURIComponent(q));
  const j = await r.json();
  renderList(j.notes || [], !!j.no_match);
  document.getElementById('pageInfo').textContent = 'Search results';
}

function renderList(notes, noMatch) {
  const el = document.getElementById('list');
  if (noMatch || !notes.length) {
    el.innerHTML = '<p>No matching notes found (weak or empty match).</p>';
    return;
  }
  el.innerHTML = notes.map(n => {
    const lines = (n.matching_lines || []).map(l => `<div style="font-size:12px;color:#52525b;margin-top:2px">↳ ${esc(l)}</div>`).join('');
    return `<div class="note" onclick="openNote(${n.id})"><b>${esc(n.title)}</b><br><small>${esc((n.tags||[]).join(', '))}</small>${lines}</div>`;
  }).join('');
}

function parseSections(md) {
  const lines = String(md || '').split('\n');
  const secs = [];
  let cur = { heading: '(Top)', start: 0, lines: [] };
  lines.forEach((line, idx) => {
    if (/^#{1,3}\s+/.test(line) && idx > 0) {
      secs.push(cur);
      cur = { heading: line.trim(), start: idx, lines: [line] };
    } else {
      cur.lines.push(line);
    }
  });
  secs.push(cur);
  return secs;
}

async function openNote(id) {
  currentNoteId = id;
  const r = await fetch('/ui/api/notes/' + id);
  const n = await r.json();
  window._noteSections = parseSections(n.body);
  const secOpts = window._noteSections.map((s, idx) => `<option value="${idx}">${esc(s.heading)}</option>`).join('');
  const linksHtml = (n.links || []).map(l => `<div class="row" style="margin-top:4px"><button type="button" class="sec" style="padding:4px 8px;font-size:12px" onclick="openNote(${l.id})">${esc(l.title)} (${esc(l.kind)})</button><button type="button" class="sec" style="padding:4px 8px;font-size:12px" onclick="removeLink(${n.id},${l.id})">Remove</button></div>`).join('') || '<small>No links</small>';
  const isArch = (n.work_status || n.status || '').toLowerCase() === 'archived';
  document.getElementById('detail').innerHTML = `
    <input id="ed_title" value="${esc(n.title)}" style="width:100%;margin-bottom:8px" />
    <textarea id="ed_body" rows="7" style="width:100%">${esc(n.body)}</textarea>
    <div style="margin-top:8px;padding:8px;border:2px solid #111">
      <div class="row"><b>Section Edit</b><select id="sec_sel" onchange="loadSection()">${secOpts}</select><button type="button" class="sec" onclick="applySection()">Apply Section</button></div>
      <textarea id="sec_body" rows="3" style="width:100%;margin-top:6px"></textarea>
    </div>
    <div class="row" style="margin-top:8px">
      <input id="app_text" placeholder="Append text..." style="flex:1" />
      <button type="button" class="sec" onclick="appendNote(${n.id})">Append</button>
    </div>
    <div class="row" style="margin-top:8px">
      <input id="ed_aliases" placeholder="Aliases (comma-separated)" value="${esc((n.aliases||[]).join(', '))}" style="flex:1" />
    </div>
    <div class="row" style="margin-top:8px">
      <input id="rf_next_step" placeholder="Next step" value="${esc(n.next_step||'')}" style="flex:1" />
      <input id="rf_status" placeholder="Status" value="${esc(n.work_status||n.status||'active')}" style="flex:1" />
      <label style="display:flex;align-items:center;gap:4px;font-size:13px"><input id="rf_review" type="checkbox" ${n.needs_review?'checked':''} />Needs review</label>
      <input id="rf_updated_by" placeholder="Updated by" value="${esc(n.updated_by||'')}" style="flex:1" />
    </div>
    <div class="row" style="margin-top:8px">
      <button onclick="saveNote(${n.id})">Save</button>
      ${isArch ? `<button class="sec" onclick="restoreNote(${n.id})">Restore</button>` : `<button class="sec" onclick="archiveNote(${n.id})">Archive</button>`}
      <select id="gpt_limit"><option value="1500">1500 chars</option><option value="5000" selected>5000 chars</option><option value="10000">10000 chars</option></select>
      <button class="sec" onclick="copyChatGPT(${n.id})">Copy for ChatGPT</button>
      <button type="button" class="sec" onclick="loadHistory(${n.id})">History (${n.history_count||0})</button>
    </div>
    <div style="margin-top:10px"><b>Links</b><div id="links_box">${linksHtml}</div>
      <div class="row" style="margin-top:6px"><input id="link_to_id" type="number" placeholder="Target Note ID" style="width:140px" /><button type="button" class="sec" onclick="addLink(${n.id})">Add Link</button></div>
    </div>
    <div id="history_box" style="margin-top:8px"></div>
    <div id="msg" style="margin-top:8px"></div>`;
  loadSection();
}

function loadSection() {
  const idx = Number(document.getElementById('sec_sel')?.value || 0);
  const sec = (window._noteSections || [])[idx];
  if (sec) document.getElementById('sec_body').value = sec.lines.join('\n');
}

function applySection() {
  const idx = Number(document.getElementById('sec_sel')?.value || 0);
  if (!window._noteSections || !window._noteSections[idx]) return;
  window._noteSections[idx].lines = document.getElementById('sec_body').value.split('\n');
  document.getElementById('ed_body').value = window._noteSections.map(s => s.lines.join('\n')).join('\n');
}

async function appendNote(id) {
  const text = document.getElementById('app_text').value;
  if (!text.trim()) return;
  const r = await fetch('/ui/api/notes/' + id + '/append', {
    method: 'POST',
    headers: {'Content-Type': 'application/json', 'X-CSRF-Token': CSRF},
    body: JSON.stringify({text})
  });
  if (r.ok) { openNote(id); loadNotes(currentArchived, currentOffset); }
}

async function saveNote(id) {
  const aliases = document.getElementById('ed_aliases').value.split(',').map(s => s.trim()).filter(Boolean);
  const r = await fetch('/ui/api/notes/' + id, {
    method: 'POST',
    headers: {'Content-Type': 'application/json', 'X-CSRF-Token': CSRF},
    body: JSON.stringify({
      title: document.getElementById('ed_title').value,
      body: document.getElementById('ed_body').value,
      next_step: document.getElementById('rf_next_step').value,
      work_status: document.getElementById('rf_status').value,
      needs_review: document.getElementById('rf_review').checked,
      updated_by: document.getElementById('rf_updated_by').value,
      aliases
    })
  });
  document.getElementById('msg').textContent = r.ok ? 'Saved' : 'Save failed';
  loadNotes(currentArchived, currentOffset);
}

async function archiveNote(id) {
  await fetch('/ui/api/notes/' + id + '/archive', { method: 'POST', headers: {'X-CSRF-Token': CSRF} });
  loadNotes(currentArchived, currentOffset);
  openNote(id);
}

async function restoreNote(id) {
  await fetch('/ui/api/notes/' + id + '/restore', { method: 'POST', headers: {'X-CSRF-Token': CSRF} });
  loadNotes(currentArchived, currentOffset);
  openNote(id);
}

async function addLink(id) {
  const toId = Number(document.getElementById('link_to_id').value);
  if (!toId) return;
  await fetch('/ui/api/notes/' + id + '/links', {
    method: 'POST',
    headers: {'Content-Type': 'application/json', 'X-CSRF-Token': CSRF},
    body: JSON.stringify({to_note_id: toId})
  });
  openNote(id);
}

async function removeLink(id, toId) {
  await fetch('/ui/api/notes/' + id + '/links/' + toId, { method: 'DELETE', headers: {'X-CSRF-Token': CSRF} });
  openNote(id);
}

async function loadHistory(id) {
  const r = await fetch('/ui/api/notes/' + id + '/history');
  const j = await r.json();
  document.getElementById('history_box').innerHTML = (j.history || []).map(h =>
    `<div style="font-size:12px;border-top:1px solid #ccc;padding:4px 0"><b>${esc(h.saved_at)}</b>: ${esc(h.snippet)}</div>`
  ).join('') || '<small>No history</small>';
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
  if (!r.ok) {
    const details = (j.details && j.details.length) ? (' — ' + j.details.join('; ')) : '';
    document.getElementById('preview').textContent = (j.error || 'Preview failed') + details;
    return;
  }
  window._stagedItems = j.items || [];
  document.getElementById('preview').innerHTML = window._stagedItems.map(i => {
    const chips = (i.suggestions || []).map(s => `<button type="button" class="sec" style="padding:2px 6px;font-size:12px" onclick="document.getElementById('stageTitle_${i.index}').value=this.textContent">${esc(s)}</button>`).join(' ');
    const canUpdate = i.existing_note_id != null;
    return `<div style="border:1px solid #444;padding:8px;margin-top:6px">
      <div class="row">
        <span>[${esc(i.status)}]</span>
        <input id="stageTitle_${i.index}" value="${esc(i.title)}" style="flex:1;min-width:180px" />
        <select id="stageAction_${i.index}">
          <option value="new" ${i.action==='new'?'selected':''}>new</option>
          ${canUpdate ? `<option value="update" ${i.action==='update'?'selected':''}>update</option>` : ''}
          <option value="skip" ${i.action==='skip'?'selected':''}>skip</option>
        </select>
        <span>(masked: ${i.masked_secrets_count})</span>
      </div>
      <div class="row" style="margin-top:4px;gap:4px">Suggestions: ${chips}</div>
    </div>`;
  }).join('') +
    `<div class="row" style="margin-top:8px"><button onclick="confirmImport('${j.staging_id}')">Confirm & Save</button><button class="sec" onclick="cancelImport('${j.staging_id}')">Cancel</button></div>`;
}

async function confirmImport(sid) {
  const items = (window._stagedItems || []).map(i => ({
    index: i.index,
    title: document.getElementById('stageTitle_' + i.index)?.value || i.title,
    action: document.getElementById('stageAction_' + i.index)?.value || i.action
  }));
  await fetch('/ui/api/import/confirm', { method: 'POST', headers: {'Content-Type': 'application/json', 'X-CSRF-Token': CSRF}, body: JSON.stringify({staging_id: sid, items}) });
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

#[cfg(test)]
mod tests {
    use super::suggest_titles;
    use std::collections::HashSet;

    #[test]
    fn suggest_titles_never_pasted_note_and_unique() {
        let mut existing = HashSet::new();
        existing.insert("meeting notes".to_string());
        let (primary, suggestions) = suggest_titles(
            Some("notes.md"),
            "Pasted Note",
            "# Meeting Notes\nAction items for Q4",
            &mut existing,
        );
        assert_ne!(primary, "Pasted Note");
        assert_eq!(primary, "Meeting Notes (2)");
        assert!(!suggestions.is_empty() && suggestions.len() <= 3);
        assert!(suggestions.iter().all(|s| s != "Pasted Note"));
    }
}
