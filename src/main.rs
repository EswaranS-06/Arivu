use second_brain::{
    auth::{
        load_stored_hash, reset_web_auth, write_new_token_interactive, write_passphrase_interactive,
    },
    config::AppConfig,
    http::build_router_with_qdrant,
    models::ModelEngine,
    storage::Storage,
    vector_store::QdrantStore,
};
use std::sync::Arc;

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let config = match AppConfig::from_env() {
        Ok(c) => Arc::new(c),
        Err(e) => {
            eprintln!("Config error: {e}");
            std::process::exit(1);
        }
    };

    match args.get(1).map(String::as_str) {
        Some("init-token") => {
            if let Err(e) = write_new_token_interactive(&config.token_hash_path(), false) {
                eprintln!("{e}");
                std::process::exit(1);
            }
            return;
        }
        Some("rotate-token") => {
            if let Err(e) = write_new_token_interactive(&config.token_hash_path(), true) {
                eprintln!("{e}");
                std::process::exit(1);
            }
            return;
        }
        Some("init-passphrase") => {
            let arg = args.get(2).map(String::as_str);
            if let Err(e) = write_passphrase_interactive(&config.passphrase_hash_path(), arg) {
                eprintln!("{e}");
                std::process::exit(1);
            }
            return;
        }
        Some("reset-auth") => {
            let passphrase_path = config.passphrase_hash_path();
            let totp_path = passphrase_path.with_file_name("totp.secret");
            if let Err(e) = reset_web_auth(&passphrase_path, &totp_path) {
                eprintln!("{e}");
                std::process::exit(1);
            }
            return;
        }
        Some("reindex") => {
            if let Err(e) = run_reindex(&config).await {
                eprintln!("Reindex error: {e}");
                std::process::exit(1);
            }
            return;
        }
        Some("import") => {
            if let Err(e) = run_import_cli(&args[2..], &config).await {
                eprintln!("Import error: {e}");
                std::process::exit(1);
            }
            return;
        }
        Some("serve") | None => {}
        Some(other) => {
            eprintln!(
                "Unknown command '{other}'. Use: serve | init-token | rotate-token | init-passphrase | reset-auth | reindex | import"
            );
            std::process::exit(1);
        }
    }

    let token_hash = match load_stored_hash(&config.token_hash_path()) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("{e}\nRun `second-brain init-token` in an interactive terminal first.");
            std::process::exit(1);
        }
    };

    eprintln!(
        "Loading embedding ({}) and reranker models...",
        config.embed_model
    );
    let models = match ModelEngine::load_with_model(&config.model_cache_dir(), &config.embed_model)
    {
        Ok(m) => m,
        Err(e) => {
            eprintln!("Model load error: {e}");
            std::process::exit(1);
        }
    };
    eprintln!("Models loaded (dim={}).", models.vector_dim);

    let storage =
        match Storage::open_with_model(&config.db_path(), &models.model_name, models.vector_dim) {
            Ok(s) => Arc::new(s),
            Err(e) => {
                eprintln!("Storage init error: {e}");
                std::process::exit(1);
            }
        };

    let qdrant = if config.vector_store == "qdrant" {
        eprintln!("Connecting to Qdrant at {}...", config.qdrant_url);
        match QdrantStore::connect(&config).await {
            Ok(q) => {
                eprintln!(
                    "Qdrant connected (collection: {}).",
                    config.qdrant_collection
                );
                Some(Arc::new(q))
            }
            Err(e) => {
                eprintln!("Qdrant init error: {e}");
                std::process::exit(1);
            }
        }
    } else {
        None
    };

    let app = build_router_with_qdrant(storage, models, Arc::clone(&config), qdrant, token_hash);
    let listener = match tokio::net::TcpListener::bind(config.bind_addr).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("Bind error on {}: {e}", config.bind_addr);
            std::process::exit(1);
        }
    };
    eprintln!(
        "effective_config SEARCH_MODE={} GATE_TYPE={} GATE_SOFT={} LOW_MATCH_THRESHOLD={:.3} GATE_X={:.3} GATE_COS={:.3} GATE_COV={:.3} GATE_BM25={:.3} GATE_W={:?} EMBED_MODEL={} RERANKER=loaded CHUNK_TOKENS={} CHUNK_CONTEXT={}",
        config.search_mode,
        config.gate_type,
        config.gate_soft,
        config.low_match_threshold,
        config.gate_x,
        config.gate_cos,
        config.gate_cov,
        config.gate_bm25,
        config.gate_w,
        config.embed_model,
        config.target_chunk_tokens,
        config.chunk_context,
    );
    eprintln!("Arivu MCP listening on {}", config.bind_addr);

    if let Err(e) = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .await
    {
        eprintln!("Server error: {e}");
        std::process::exit(1);
    }
}

async fn run_reindex(config: &AppConfig) -> Result<(), String> {
    let db_path = config.db_path();
    if !db_path.exists() {
        return Err(format!("Database not found at {}", db_path.display()));
    }
    let bak_name = format!(
        "{}.bak.{}",
        db_path.display(),
        chrono::Utc::now().format("%Y%m%d%H%M%S")
    );
    std::fs::copy(&db_path, &bak_name).map_err(|e| format!("backup DB before reindex: {e}"))?;
    eprintln!("Backed up DB to {bak_name}");

    let models = ModelEngine::load_with_model(&config.model_cache_dir(), &config.embed_model)?;
    let notes = Storage::list_notes_for_reindex(&db_path)?;
    eprintln!(
        "Reindexing {} active notes with {} (dim={})...",
        notes.len(),
        models.model_name,
        models.vector_dim
    );

    let mut items = Vec::with_capacity(notes.len());
    for (id, title, tags_json, md) in notes {
        let embedded = models
            .chunk_and_embed_batched(
                title.clone(),
                md,
                config.target_chunk_tokens,
                config.chunk_context,
                config.embed_batch,
                config.embed_sort,
            )
            .await?;
        let chunks: Vec<second_brain::storage::NewChunk> = embedded
            .into_iter()
            .map(|(p, v)| {
                let fts = if config.chunk_context {
                    format!("{}\n{}", p.context_line, p.content)
                } else {
                    p.content.clone()
                };
                second_brain::storage::NewChunk {
                    section: p.section,
                    content: p.content,
                    summary: p.summary,
                    fts_content: fts,
                    token_count: p.token_count,
                    embedding: v,
                }
            })
            .collect();
        items.push((id, title, tags_json, chunks));
    }

    Storage::apply_reindex(&db_path, &models.model_name, models.vector_dim, &items)?;
    eprintln!("Reindex complete.");
    Ok(())
}

async fn run_import_cli(args: &[String], config: &AppConfig) -> Result<(), String> {
    let mut export_dir: Option<String> = None;
    let mut user_id = config.user_id.clone();
    let mut apply = false;
    let mut audit = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--user" => {
                i += 1;
                user_id = args
                    .get(i)
                    .cloned()
                    .ok_or_else(|| "--user requires a value".to_string())?;
            }
            "--apply" => apply = true,
            "--audit" => audit = true,
            other if !other.starts_with('-') && export_dir.is_none() => {
                export_dir = Some(other.to_string());
            }
            other => return Err(format!("Unknown import flag '{other}'")),
        }
        i += 1;
    }
    let dir = export_dir.ok_or_else(|| {
        "Usage: second-brain import <export_dir> [--user <id>] [--apply] [--audit]".to_string()
    })?;
    if audit {
        let rep = second_brain::importer::run_audit(
            std::path::Path::new(&dir),
            &config.import_exclude_headings,
        )?;
        println!(
            "audit files={} excluded_sections={} secret_notes={} secret_sections={} secret_in_excluded_sections={} empty_after_filter={}",
            rep.total_md_files,
            rep.excluded_sections_skipped,
            rep.secret_notes.len(),
            rep.secret_sections.len(),
            rep.secret_in_excluded_sections.len(),
            rep.empty_after_filter.len()
        );
        if !rep.secret_notes.is_empty() {
            println!("secret_notes={:?}", rep.secret_notes);
        }
        if !rep.secret_sections.is_empty() {
            println!("secret_sections={:?}", rep.secret_sections);
        }
        if !rep.secret_in_excluded_sections.is_empty() {
            println!(
                "secret_in_excluded_sections={:?}",
                rep.secret_in_excluded_sections
            );
        }
        if !rep.empty_after_filter.is_empty() {
            println!("empty_after_filter={:?}", rep.empty_after_filter);
        }
        return Ok(());
    }
    let rep = second_brain::importer::run_import(
        std::path::Path::new(&dir),
        &user_id,
        apply,
        config,
        None,
    )
    .await?;
    println!(
        "import dry_run={} files={} added={} updated={} skipped={} rejected_notes={} secret_skipped_notes={} empty_notes={} rejected_sections={} changelog_skipped={} missing={} tokens_est={} time_s={:.2}",
        rep.dry_run,
        rep.total_md_files,
        rep.added.len(),
        rep.updated.len(),
        rep.skipped.len(),
        rep.rejected_notes.len(),
        rep.secret_skipped_notes.len(),
        rep.empty_notes.len(),
        rep.rejected_sections.len(),
        rep.changelog_sections_skipped,
        rep.missing_in_export.len(),
        rep.total_tokens_est,
        rep.elapsed_secs
    );
    if !rep.secret_skipped_notes.is_empty() {
        println!("secret_skipped_notes={:?}", rep.secret_skipped_notes);
    }
    if !rep.rejected_sections.is_empty() {
        println!("rejected_sections={:?}", rep.rejected_sections);
    }
    if !rep.missing_in_export.is_empty() {
        println!("missing_in_export={:?}", rep.missing_in_export);
    }
    Ok(())
}
