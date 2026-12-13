use crate::auth::verify_bearer;
use crate::config::AppConfig;
use crate::models::ModelEngine;
use crate::storage::Storage;
use crate::tools::MemoryService;
use crate::vector_store::QdrantStore;
use axum::{
    Router,
    body::Body,
    extract::{ConnectInfo, DefaultBodyLimit, State},
    http::{Request, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
};
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const MAX_RATE_BUCKETS: usize = 10_000;
const IDLE_BUCKET_TTL: Duration = Duration::from_secs(600);
const FAILED_AUTH_PER_MIN: u32 = 10;

pub struct RateLimiter {
    per_min: u32,
    burst: u32,
    max_buckets: usize,
    buckets: Mutex<HashMap<String, (f64, Instant)>>,
}

impl RateLimiter {
    pub fn new(per_min: u32) -> Self {
        Self::new_with_burst(per_min, per_min)
    }

    pub fn new_with_burst(per_min: u32, burst: u32) -> Self {
        Self::with_limits(per_min, burst, MAX_RATE_BUCKETS)
    }

    pub fn with_limits(per_min: u32, burst: u32, max_buckets: usize) -> Self {
        Self {
            per_min,
            burst: burst.max(1),
            max_buckets: max_buckets.max(1),
            buckets: Mutex::new(HashMap::new()),
        }
    }

    pub fn bucket_count(&self) -> usize {
        self.buckets.lock().map(|m| m.len()).unwrap_or(0)
    }

    pub fn allow(&self, key: &str) -> bool {
        self.allow_at_with_retry(key, Instant::now()).is_ok()
    }

    pub fn allow_with_retry(&self, key: &str) -> Result<(), u64> {
        self.allow_at_with_retry(key, Instant::now())
    }

    pub fn allow_at(&self, key: &str, now: Instant) -> bool {
        self.allow_at_with_retry(key, now).is_ok()
    }

    pub fn allow_at_with_retry(&self, key: &str, now: Instant) -> Result<(), u64> {
        if self.per_min == 0 {
            return Ok(());
        }
        let cap = self.burst as f64;
        let rate_per_sec = (self.per_min as f64) / 60.0;
        let mut map = match self.buckets.lock() {
            Ok(g) => g,
            Err(_) => return Ok(()),
        };
        if !map.contains_key(key) && map.len() >= self.max_buckets {
            map.retain(|_, (_, last)| now.saturating_duration_since(*last) < IDLE_BUCKET_TTL);
            if map.len() >= self.max_buckets
                && let Some(oldest_k) = map
                    .iter()
                    .min_by_key(|(_, (_, last))| *last)
                    .map(|(k, _)| k.clone())
            {
                map.remove(&oldest_k);
            }
        }
        let entry = map.entry(key.to_string()).or_insert((cap, now));
        let elapsed = now.saturating_duration_since(entry.1).as_secs_f64();
        entry.0 = (entry.0 + elapsed * rate_per_sec).min(cap);
        entry.1 = now;
        if entry.0 >= 1.0 {
            entry.0 -= 1.0;
            Ok(())
        } else {
            let needed = (1.0 - entry.0).max(0.0);
            let secs = (needed / rate_per_sec).ceil().max(1.0) as u64;
            Err(secs)
        }
    }
}

#[derive(Clone)]
pub struct SecurityState {
    pub allowed_hosts: Vec<String>,
    pub token_hash_hex: String,
    pub trust_proxy: bool,
    pub limiter: Arc<RateLimiter>,
    pub fail_limiter: Arc<RateLimiter>,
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
        trust_proxy: config.trust_proxy,
        limiter: Arc::new(RateLimiter::new_with_burst(
            config.rate_limit_per_min,
            config.rate_burst,
        )),
        fail_limiter: Arc::new(RateLimiter::new_with_burst(
            FAILED_AUTH_PER_MIN,
            FAILED_AUTH_PER_MIN,
        )),
    });

    let ui_state = Arc::new(crate::webui::WebUiState::new(
        Arc::clone(&storage),
        Arc::clone(&models),
        Arc::clone(&config),
        qdrant.clone(),
    ));

    Router::new()
        .route_service("/mcp", mcp_service.clone())
        .route_service("/mcp/", mcp_service)
        .merge(crate::webui::ui_router(ui_state))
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

    let peer_ip = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ci| ci.0.ip().to_string());
    let client_ip = if state.trust_proxy {
        req.headers()
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.split(',').next())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or(peer_ip)
            .unwrap_or_else(|| "local".to_string())
    } else {
        peer_ip.unwrap_or_else(|| "local".to_string())
    };

    let ip_key = format!("ip:{client_ip}");
    if let Err(retry_after) = state.limiter.allow_with_retry(&ip_key) {
        eprintln!("{method} {path} -> 429");
        return too_many_requests(retry_after);
    }

    if path == "/ui" || path.starts_with("/ui/") {
        let resp = next.run(req).await;
        eprintln!("{method} {path} -> {}", resp.status().as_u16());
        return resp;
    }

    let auth_header = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok());

    if !verify_bearer(auth_header, &state.token_hash_hex) {
        let fail_key = format!("fail:{client_ip}");
        if let Err(retry_after) = state.fail_limiter.allow_with_retry(&fail_key) {
            eprintln!("{method} {path} -> 429 (auth failures)");
            return too_many_requests(retry_after);
        }
        eprintln!("{method} {path} -> 401");
        return (StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
    }

    let tok_key = format!("tok:{}", state.token_hash_hex);
    if let Err(retry_after) = state.limiter.allow_with_retry(&tok_key) {
        eprintln!("{method} {path} -> 429");
        return too_many_requests(retry_after);
    }

    let resp = next.run(req).await;
    eprintln!("{method} {path} -> {}", resp.status().as_u16());
    resp
}

fn too_many_requests(retry_after: u64) -> Response {
    (
        StatusCode::TOO_MANY_REQUESTS,
        [(header::RETRY_AFTER, retry_after.to_string())],
        "Rate limit exceeded",
    )
        .into_response()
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
