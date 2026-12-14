use std::net::SocketAddr;
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct AppConfig {
    pub bind_addr: SocketAddr,
    pub allowed_hosts: Vec<String>,
    pub data_dir: PathBuf,
    pub low_match_threshold: f32,
    pub max_body_bytes: usize,
    pub max_title_bytes: usize,
    pub max_markdown_bytes: usize,
    pub max_tags_count: usize,
    pub max_query_bytes: usize,
    pub search_mode: String,
    pub target_chunk_tokens: usize,
    pub chunk_context: bool,
    pub vector_store: String,
    pub qdrant_url: String,
    pub qdrant_api_key: Option<String>,
    pub qdrant_collection: String,
    pub qdrant_hybrid: bool,
    pub user_id: String,
    pub gate_type: String,
    pub gate_x: f32,
    pub embed_model: String,
    pub dup_sim_threshold: f32,
    pub conflict_sim_threshold: f32,
    pub gate_cos: f32,
    pub gate_cov: f32,
    pub gate_bm25: f32,
    pub gate_w: [f32; 4],
    pub gate_soft: bool,
    pub embed_batch: usize,
    pub embed_sort: bool,
    pub import_terms: bool,
    pub import_exclude_headings: Vec<String>,
    pub rate_limit_per_min: u32,
    pub rate_burst: u32,
    pub trust_proxy: bool,
    pub web_no_auth: bool,
}

impl AppConfig {
    pub fn from_env() -> Result<Self, String> {
        let bind_raw = std::env::var("BIND_ADDR").unwrap_or_else(|_| "127.0.0.1:8000".to_string());
        let bind_addr: SocketAddr = bind_raw
            .parse()
            .map_err(|e| format!("Invalid BIND_ADDR '{bind_raw}': {e}"))?;

        let allowed_raw = std::env::var("ALLOWED_HOSTS")
            .unwrap_or_else(|_| "127.0.0.1:8000,localhost:8000,127.0.0.1,localhost".to_string());
        let allowed_hosts: Vec<String> = allowed_raw
            .split(',')
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect();

        let data_dir =
            PathBuf::from(std::env::var("DATA_DIR").unwrap_or_else(|_| "./data".to_string()));

        let low_match_threshold: f32 = std::env::var("LOW_MATCH_THRESHOLD")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0.15);

        let max_body_bytes: usize = std::env::var("MAX_BODY_BYTES")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(256 * 1024);

        let search_mode =
            std::env::var("SEARCH_MODE").unwrap_or_else(|_| "hybrid_rerank".to_string());
        let target_chunk_tokens: usize = std::env::var("CHUNK_TOKENS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(400);
        let chunk_context = std::env::var("CHUNK_CONTEXT")
            .map(|v| v != "0" && !v.eq_ignore_ascii_case("false"))
            .unwrap_or(true);
        let vector_store = std::env::var("VECTOR_STORE")
            .unwrap_or_else(|_| "sqlite".to_string())
            .to_ascii_lowercase();
        let qdrant_url =
            std::env::var("QDRANT_URL").unwrap_or_else(|_| "http://127.0.0.1:6334".to_string());
        let qdrant_api_key = std::env::var("QDRANT_API_KEY")
            .ok()
            .filter(|s| !s.trim().is_empty());
        let qdrant_collection = std::env::var("QDRANT_COLLECTION")
            .unwrap_or_else(|_| "second_brain_chunks".to_string());
        let qdrant_hybrid = std::env::var("QDRANT_HYBRID")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);
        let user_id = std::env::var("USER_ID")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "default".to_string());
        let gate_type = std::env::var("GATE_TYPE")
            .unwrap_or_else(|_| "raw".to_string())
            .to_ascii_lowercase();
        let gate_x: f32 = std::env::var("GATE_X")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0.02);
        let embed_model = std::env::var("EMBED_MODEL")
            .unwrap_or_else(|_| "bge-small".to_string())
            .to_ascii_lowercase();
        let dup_sim_threshold: f32 = std::env::var("DUP_SIM_THRESHOLD")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0.98);
        let conflict_sim_threshold: f32 = std::env::var("CONFLICT_SIM_THRESHOLD")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0.86);
        let gate_cos: f32 = std::env::var("GATE_COS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0.55);
        let gate_cov: f32 = std::env::var("GATE_COV")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0.50);
        let gate_bm25: f32 = std::env::var("GATE_BM25")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0.50);
        let gate_w = parse_gate_w(std::env::var("GATE_W").ok().as_deref());
        let gate_soft = std::env::var("GATE_SOFT")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);
        let embed_batch: usize = std::env::var("EMBED_BATCH")
            .ok()
            .and_then(|v| v.parse().ok())
            .filter(|&v| v > 0)
            .unwrap_or(16);
        let embed_sort = std::env::var("EMBED_SORT")
            .map(|v| v != "0" && !v.eq_ignore_ascii_case("false"))
            .unwrap_or(true);
        let import_terms = std::env::var("IMPORT_TERMS")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);
        let import_exclude_headings: Vec<String> = std::env::var("IMPORT_EXCLUDE_HEADINGS")
            .map(|raw| {
                raw.split(',')
                    .map(|s| s.trim().to_ascii_lowercase())
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_else(|_| vec!["change log".to_string(), "changelog".to_string()]);
        let rate_limit_per_min: u32 = std::env::var("RATE_LIMIT_PER_MIN")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(60);
        let rate_burst: u32 = std::env::var("RATE_BURST")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(30);
        let trust_proxy = std::env::var("TRUST_PROXY")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);
        let web_no_auth = std::env::var("WEB_NO_AUTH")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);
        if web_no_auth && !bind_raw.trim().starts_with("127.0.0.1:") {
            return Err(format!(
                "WEB_NO_AUTH=1 is only allowed when BIND_ADDR starts with 127.0.0.1: (got '{bind_raw}')"
            ));
        }

        Ok(Self {
            bind_addr,
            allowed_hosts,
            data_dir,
            low_match_threshold,
            max_body_bytes,
            max_title_bytes: 256,
            max_markdown_bytes: 128 * 1024,
            max_tags_count: 20,
            max_query_bytes: 512,
            search_mode,
            target_chunk_tokens,
            chunk_context,
            vector_store,
            qdrant_url,
            qdrant_api_key,
            qdrant_collection,
            qdrant_hybrid,
            user_id,
            gate_type,
            gate_x,
            embed_model,
            dup_sim_threshold,
            conflict_sim_threshold,
            gate_cos,
            gate_cov,
            gate_bm25,
            gate_w,
            gate_soft,
            embed_batch,
            embed_sort,
            import_terms,
            import_exclude_headings,
            rate_limit_per_min,
            rate_burst,
            trust_proxy,
            web_no_auth,
        })
    }

    pub fn db_path(&self) -> PathBuf {
        self.data_dir.join("memory.db")
    }

    pub fn token_hash_path(&self) -> PathBuf {
        self.data_dir.join("token.sha256")
    }

    pub fn passphrase_hash_path(&self) -> PathBuf {
        self.data_dir.join("passphrase.argon2")
    }

    pub fn model_cache_dir(&self) -> PathBuf {
        self.data_dir.join("models")
    }
}

fn parse_gate_w(raw: Option<&str>) -> [f32; 4] {
    let default = [-4.0, 5.0, 2.5, 1.5];
    let Some(s) = raw else {
        return default;
    };
    let vals: Vec<f32> = s.split(',').filter_map(|p| p.trim().parse().ok()).collect();
    if vals.len() == 4 {
        [vals[0], vals[1], vals[2], vals[3]]
    } else {
        default
    }
}
