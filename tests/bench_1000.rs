use second_brain::storage::{NewChunk, Storage};
use std::time::Instant;

fn rss_mb() -> f64 {
    if let Ok(s) = std::fs::read_to_string("/proc/self/status") {
        for line in s.lines() {
            if let Some(rest) = line.strip_prefix("VmRSS:") {
                let kb: f64 = rest
                    .split_whitespace()
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0.0);
                return kb / 1024.0;
            }
        }
    }
    0.0
}

#[test]
#[ignore]
fn bench_1000_notes() {
    let dir = std::env::temp_dir().join(format!("arivu_bench_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let db_path = dir.join("bench.db");
    let dim = 384usize;
    let storage = Storage::open_with_model(&db_path, "bench-model", dim).unwrap();
    let emb = vec![0.01_f32; dim];

    let t_insert = Instant::now();
    for i in 0..1000 {
        let title = format!("Benchmark Note {i:04}");
        let body = format!(
            "## Overview\nThis is note {i} covering kubernetes deployment, rust async runtime, and sqlite wal performance.\n\n## Details\nLatency target p95 under 50ms for topic {i}."
        );
        let chunks = vec![NewChunk {
            section: title.clone(),
            content: body.clone(),
            summary: String::new(),
            fts_content: body.clone(),
            token_count: body.split_whitespace().count(),
            embedding: emb.clone(),
        }];
        storage
            .save_note(&title, "note", &["bench".to_string()], &body, &chunks)
            .unwrap();
    }
    let insert_ms = t_insert.elapsed().as_secs_f64() * 1000.0;

    // 1. Search p50/p95 over 50 queries
    let mut search_ms = Vec::with_capacity(50);
    for i in 0..50 {
        let q = format!("kubernetes topic {}", i * 17 % 1000);
        let t = Instant::now();
        let _ = storage
            .search_candidates_mode(&q, Some(&emb), 20, true)
            .unwrap();
        search_ms.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    search_ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let search_p50 = search_ms[search_ms.len() / 2];
    let search_p95 = search_ms[(search_ms.len() * 95) / 100];

    // 2. List page load (50 items, offset 0 and offset 500)
    let t_list = Instant::now();
    let (page, total) = storage.list_notes_paginated(false, 0, 50).unwrap();
    let list_ms = t_list.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(total, 1000);
    assert_eq!(page.len(), 50);

    // 3. 10k char preview/export
    let big_body = "word ".repeat(2500);
    let big_chunks = vec![NewChunk {
        section: "Big Note".to_string(),
        content: big_body.clone(),
        summary: String::new(),
        fts_content: big_body.clone(),
        token_count: 2500,
        embedding: emb.clone(),
    }];
    let big_res = storage
        .save_note("Big Note", "note", &[], &big_body, &big_chunks)
        .unwrap();
    let t_10k = Instant::now();
    let detail = storage.get_note(big_res.id, None).unwrap().unwrap();
    let _preview: String = detail.markdown.chars().take(10000).collect();
    let preview_10k_ms = t_10k.elapsed().as_secs_f64() * 1000.0;

    // 4. 1 scanned page (tesseract check if available, else report skipped)
    let scan_ms = if std::process::Command::new("tesseract")
        .arg("--version")
        .output()
        .is_ok()
    {
        // Create a tiny 1-bit PBM image and run tesseract on it
        let pbm_path = dir.join("page1.pbm");
        let mut pbm = b"P4\n64 64\n".to_vec();
        pbm.resize(pbm.len() + 64 * 8, 0xff);
        std::fs::write(&pbm_path, pbm).unwrap();
        let t_scan = Instant::now();
        let _ = std::process::Command::new("tesseract")
            .arg(&pbm_path)
            .arg("stdout")
            .output();
        Some(t_scan.elapsed().as_secs_f64() * 1000.0)
    } else {
        None
    };

    let ram = rss_mb();
    println!("BENCH_1000_RESULTS:");
    println!("  insert_1000_ms: {insert_ms:.2}");
    println!("  search_p50_ms: {search_p50:.2}");
    println!("  search_p95_ms: {search_p95:.2}");
    println!("  list_page_50_ms: {list_ms:.2}");
    println!("  preview_10k_ms: {preview_10k_ms:.2}");
    match scan_ms {
        Some(ms) => println!("  scanned_page_ms: {ms:.2}"),
        None => println!("  scanned_page_ms: N/A (tesseract not installed)"),
    }
    println!("  ram_rss_mb: {ram:.2}");
    let _ = std::fs::remove_dir_all(&dir);
}
