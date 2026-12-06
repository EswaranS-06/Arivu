use crate::auth::verify_bearer;
use crate::config::AppConfig;
use crate::models::ModelEngine;
use crate::storage::Storage;
use crate::tools::MemoryService;
use crate::vector_store::QdrantStore;
use axum::{
    Router,
    body::Body,
    extract::{DefaultBodyLimit, State},
    http::{Request, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
};
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub struct RateLimiter {
    per_min: u32,
    buckets: Mutex<HashMap<String, (f64, Instant)>>,
}

impl RateLimiter {
    pub fn new(per_min: u32) -> Self {
        Self {
            per_min,
            buckets: Mutex::new(HashMap::new()),
        }
    }

    pub fn allow(&self, key: &str) -> bool {
        self.allow_at(key, Instant::now())
    }

    pub fn allow_at(&self, key: &str, now: Instant) -> bool {
        if self.per_min == 0 {
            return true;
        }
        let cap = self.per_min as f64;
        let rate_per_sec = cap / 60.0;
        let mut map = match self.buckets.lock() {
            Ok(g) => g,
            Err(_) => return true,
        };
        let entry = map.entry(key.to_string()).or_insert((cap, now));
        let elapsed = now.saturating_duration_since(entry.1).as_secs_f64();
        entry.0 = (entry.0 + elapsed * rate_per_sec).min(cap);
        entry.1 = now;
        if entry.0 >= 1.0 {
            entry.0 -= 1.0;
            true
        } else {
            false
        }
    }
}

#[derive(Clone)]
pub struct SecurityState {
    pub allowed_hosts: Vec<String>,
    pub token_hash_hex: String,
    pub limiter: Arc<RateLimiter>,
}

pub fn build_router(
    storage: Arc<Storage>,
    models: Arc<ModelEngine>,
    config: Arc<AppConfig>,
    token_hash_hex: String,
) -> Router {
    build_router_with_qdrant(storage, models, config, None, token_hash_hex)
}

pub fn build_router_with_qdrant(
    storage: Arc<Storage>,
    models: Arc<ModelEngine>,
    config: Arc<AppConfig>,
    qdrant: Option<Arc<QdrantStore>>,
    token_hash_hex: String,
) -> Router {
    let svc_storage = Arc::clone(&storage);
    let svc_models = Arc::clone(&models);
    let svc_config = Arc::clone(&config);
    let svc_qdrant = qdrant.clone();

    let mcp_service = StreamableHttpService::new(
        move || {
            Ok(MemoryService::new(
                Arc::clone(&svc_storage),
                Arc::clone(&svc_models),
                Arc::clone(&svc_config),
                svc_qdrant.clone(),
            ))
        },
        Arc::new(LocalSessionManager::default()),
        StreamableHttpServerConfig::default(),
    );

    let sec_state = Arc::new(SecurityState {
        allowed_hosts: config.allowed_hosts.clone(),
        token_hash_hex,
        limiter: Arc::new(RateLimiter::new(config.rate_limit_per_min)),
    });

    Router::new()
        .route_service("/mcp", mcp_service.clone())
        .route_service("/mcp/", mcp_service)
        .layer(DefaultBodyLimit::max(config.max_body_bytes))
        .layer(middleware::from_fn_with_state(
            sec_state,
            security_middleware,
        ))
}

async fn security_middleware(
    State(state): State<Arc<SecurityState>>,
    req: Request<Body>,
    next: Next,
) -> Response {
    let method = req.method().clone();
    let path = req.uri().path().to_string(); // path only, never query string

    let host_ok = req
        .headers()
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .map(|h| is_host_allowed(h, &state.allowed_hosts))
        .unwrap_or(false);

    if !host_ok {
        eprintln!("{method} {path} -> 403 (host rejected)");
        return (StatusCode::FORBIDDEN, "Forbidden: host not allowed").into_response();
    }

    if let Some(origin_val) = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
    {
        let origin_ok = extract_origin_host(origin_val)
            .map(|h| is_host_allowed(&h, &state.allowed_hosts))
            .unwrap_or(false);
        if !origin_ok {
            eprintln!("{method} {path} -> 403 (origin rejected)");
            return (StatusCode::FORBIDDEN, "Forbidden: origin not allowed").into_response();
        }
    }

    let auth_header = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok());

    if !verify_bearer(auth_header, &state.token_hash_hex) {
        eprintln!("{method} {path} -> 401");
        return (StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
    }

    let client_ip = req
        .headers()
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(',').next())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("local");
    let ip_key = format!("ip:{client_ip}");
    let tok_key = format!("tok:{}", state.token_hash_hex);
    if !state.limiter.allow(&ip_key) || !state.limiter.allow(&tok_key) {
        eprintln!("{method} {path} -> 429");
        return (StatusCode::TOO_MANY_REQUESTS, "Rate limit exceeded").into_response();
    }

    let resp = next.run(req).await;
    eprintln!("{method} {path} -> {}", resp.status().as_u16());
    resp
}

fn is_host_allowed(raw_host: &str, allowed: &[String]) -> bool {
    let h = raw_host.trim().to_ascii_lowercase();
    if h.is_empty() {
        return false;
    }
    let host_no_port = h.split(':').next().unwrap_or(&h);
    allowed.iter().any(|a| a == &h || a == host_no_port)
}

fn extract_origin_host(origin: &str) -> Option<String> {
    let rest = origin
        .strip_prefix("https://")
        .or_else(|| origin.strip_prefix("http://"))?;
    let host_part = rest.split('/').next()?;
    if host_part.is_empty() {
        None
    } else {
        Some(host_part.to_ascii_lowercase())
    }
}
