use crate::config::AppConfig;
use crate::models::ModelEngine;
use crate::secrets::validate_no_secrets;
use crate::storage::{NewChunk, Storage};
use regex::Regex;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Instant;

#[derive(Clone, Debug, Default)]
pub struct ImportReport {
    pub dry_run: bool,
    pub total_md_files: usize,
    pub added: Vec<String>,
    pub updated: Vec<String>,
    pub skipped: Vec<String>,
    pub rejected_notes: Vec<String>,
    pub secret_skipped_notes: Vec<String>,
    pub empty_notes: Vec<String>,
    pub rejected_sections: Vec<(String, String)>,
    pub changelog_sections_skipped: usize,
    pub missing_in_export: Vec<String>,
    pub total_tokens_est: usize,
    pub elapsed_secs: f64,
}

#[derive(Clone, Debug, Default)]
pub struct AuditReport {
    pub total_md_files: usize,
    pub excluded_sections_skipped: usize,
    pub secret_notes: Vec<(String, String)>,
    pub secret_sections: Vec<(String, String, String)>,
    pub empty_after_filter: Vec<String>,
}

#[derive(Clone, Debug, Default)]
struct IndexMeta {
    note_type: String,
    tags: Vec<String>,
    extra_terms: String,
}

fn hash_suffix_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\s+[0-9a-fA-F]{32}$").expect("valid hash regex"))
}

pub fn clean_notion_title(stem: &str, rel_path: &str, seen_lower: &HashSet<String>) -> String {
    let raw = hash_suffix_re().replace(stem, "").trim().to_string();
    let low = raw.to_ascii_lowercase();
    let is_lookup = rel_path.contains("Memory Lookup/");
    if seen_lower.contains(&low) {
        if is_lookup {
            format!("{raw} (Lookup)")
        } else {
            format!("{raw} (2)")
        }
    } else {
        raw
    }
}

pub fn filter_sections_for_import(
    title: &str,
    markdown: &str,
) -> (String, usize, Vec<(String, String)>) {
    let defaults = ["change log".to_string(), "changelog".to_string()];
    filter_sections_with_exclusions(title, markdown, &defaults)
}

pub fn filter_sections_with_exclusions(
    title: &str,
    markdown: &str,
    exclude_headings: &[String],
) -> (String, usize, Vec<(String, String)>) {
    let mut sections: Vec<(String, Vec<String>)> = Vec::new();
    let mut cur_heading = "(intro)".to_string();
    let mut cur_lines: Vec<String> = Vec::new();

    for line in markdown.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with('#') {
            let level = trimmed.chars().take_while(|&c| c == '#').count();
            if (1..=6).contains(&level) {
                let heading = trimmed[level..].trim();
                if !heading.is_empty() {
                    if !cur_lines.is_empty() {
                        sections.push((cur_heading, cur_lines));
                        cur_lines = Vec::new();
                    }
                    cur_heading = heading.to_string();
                }
            }
        }
        cur_lines.push(line.to_string());
    }
    if !cur_lines.is_empty() {
        sections.push((cur_heading, cur_lines));
    }

    let mut kept_parts = Vec::new();
    let mut excluded_skipped = 0usize;
    let mut rejected_secs = Vec::new();

    for (heading, lines) in sections {
        let h_low = heading.to_ascii_lowercase();
        if exclude_headings
            .iter()
            .any(|ex| !ex.is_empty() && h_low.contains(ex.as_str()))
        {
            excluded_skipped += 1;
            continue;
        }
        let body = lines.join("\n");
        if body.trim().is_empty() {
            continue;
        }
        if validate_no_secrets("", &[], &body).is_err() {
            rejected_secs.push((title.to_string(), heading));
            continue;
        }
        kept_parts.push(body);
    }

    (
        kept_parts.join("\n\n").trim().to_string(),
        excluded_skipped,
        rejected_secs,
    )
}

fn collect_files(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                collect_files(&p, ext, out);
            } else if p
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case(ext))
            {
                out.push(p);
            }
        }
    }
}

fn load_csv_metadata(export_dir: &Path, include_terms: bool) -> HashMap<String, IndexMeta> {
    let mut csvs = Vec::new();
    collect_files(export_dir, "csv", &mut csvs);
    csvs.sort();

    let mut lookup_terms: HashMap<String, Vec<String>> = HashMap::new();
    if include_terms {
        for p in &csvs {
            let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if !name.contains("Memory Lookup") || name.contains("_all") {
                continue;
            }
            if let Ok(raw) = std::fs::read_to_string(p) {
                for row in parse_simple_csv(&raw) {
                    let term = row.get("Term").map(String::as_str).unwrap_or("").trim();
                    let aka = row
                        .get("Also known as")
                        .map(String::as_str)
                        .unwrap_or("")
                        .trim();
                    let pages = row.get("Pages").map(String::as_str).unwrap_or("").trim();
                    if term.is_empty() || pages.is_empty() {
                        continue;
                    }
                    let combined = if aka.is_empty() {
                        term.to_string()
                    } else {
                        format!("{term} {aka}")
                    };
                    for page in pages.split(',') {
                        let clean_p = page
                            .split(" (")
                            .next()
                            .unwrap_or(page)
                            .trim()
                            .to_ascii_lowercase();
                        if !clean_p.is_empty() {
                            lookup_terms
                                .entry(clean_p)
                                .or_default()
                                .push(combined.clone());
                        }
                    }
                }
            }
        }
    }

    let mut meta_map: HashMap<String, IndexMeta> = HashMap::new();
    for p in &csvs {
        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if !name.contains("Memory Index") || name.contains("_all") {
            continue;
        }
        if let Ok(raw) = std::fs::read_to_string(p) {
            for row in parse_simple_csv(&raw) {
                let title = row.get("Name").map(String::as_str).unwrap_or("").trim();
                if title.is_empty() {
                    continue;
                }
                let ntype = row
                    .get("Type")
                    .map(|s| s.trim().to_ascii_lowercase())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "note".to_string());
                let mut tags = Vec::new();
                if let Some(st) = row
                    .get("Status")
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                {
                    tags.push(format!("status:{}", st.to_ascii_lowercase()));
                }
                for col in ["Topics", "Keywords"] {
                    if let Some(val) = row.get(col) {
                        for part in val.split(',') {
                            let clean = part.split(" (").next().unwrap_or(part).trim();
                            if !clean.is_empty() && tags.len() < 15 {
                                tags.push(clean.chars().take(40).collect());
                            }
                        }
                    }
                }
                let mut extra = Vec::new();
                if include_terms {
                    for col in ["Summary", "Keywords", "Topics"] {
                        if let Some(val) = row.get(col).map(|s| s.trim()).filter(|s| !s.is_empty())
                        {
                            extra.push(val.to_string());
                        }
                    }
                    if let Some(lk) = lookup_terms.get(&title.to_ascii_lowercase()) {
                        extra.extend(lk.iter().cloned());
                    }
                }
                meta_map.insert(
                    title.to_ascii_lowercase(),
                    IndexMeta {
                        note_type: ntype,
                        tags,
                        extra_terms: extra.join(" "),
                    },
                );
            }
        }
    }
    meta_map
}

fn parse_simple_csv(raw: &str) -> Vec<HashMap<String, String>> {
    let text = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let mut rows = Vec::new();
    let mut records: Vec<Vec<String>> = Vec::new();
    let mut cur_row: Vec<String> = Vec::new();
    let mut cur_field = String::new();
    let mut in_quotes = false;
    let mut chars = text.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    cur_field.push('"');
                    chars.next();
                } else {
                    in_quotes = false;
                }
            } else {
                cur_field.push(ch);
            }
        } else {
            match ch {
                '"' => in_quotes = true,
                ',' => {
                    cur_row.push(cur_field.clone());
                    cur_field.clear();
                }
                '\n' => {
                    cur_row.push(cur_field.clone());
                    cur_field.clear();
                    records.push(cur_row.clone());
                    cur_row.clear();
                }
                '\r' => {}
                _ => cur_field.push(ch),
            }
        }
    }
    if !cur_field.is_empty() || !cur_row.is_empty() {
        cur_row.push(cur_field);
        records.push(cur_row);
    }

    if records.is_empty() {
        return rows;
    }
    let headers = &records[0];
    for rec in records.iter().skip(1) {
        if rec.iter().all(|c| c.trim().is_empty()) {
            continue;
        }
        let mut map = HashMap::new();
        for (i, h) in headers.iter().enumerate() {
            let val = rec.get(i).cloned().unwrap_or_default();
            map.insert(h.trim().to_string(), val);
        }
        rows.push(map);
    }
    rows
}

fn compute_content_hash(
    title: &str,
    note_type: &str,
    tags: &[String],
    extra: &str,
    md: &str,
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(title.as_bytes());
    hasher.update(b"\0");
    hasher.update(note_type.as_bytes());
    hasher.update(b"\0");
    hasher.update(tags.join(",").as_bytes());
    hasher.update(b"\0");
    hasher.update(extra.as_bytes());
    hasher.update(b"\0");
    hasher.update(md.as_bytes());
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub async fn run_import(
    export_dir: &Path,
    user_id: &str,
    apply: bool,
    config: &AppConfig,
    models: Option<&std::sync::Arc<ModelEngine>>,
) -> Result<ImportReport, String> {
    let t0 = Instant::now();
    if !export_dir.exists() {
        return Err(format!(
            "Export directory not found: {}",
            export_dir.display()
        ));
    }

    let mut md_files = Vec::new();
    collect_files(export_dir, "md", &mut md_files);
    md_files.sort();

    let meta_map = load_csv_metadata(export_dir, config.import_terms);
    let mut seen_titles = HashSet::new();
    let mut report = ImportReport {
        dry_run: !apply,
        total_md_files: md_files.len(),
        ..Default::default()
    };

    struct PreparedNote {
        title: String,
        note_type: String,
        tags: Vec<String>,
        extra_terms: String,
        markdown: String,
        hash: String,
    }

    let mut prepared = Vec::new();
    for path in &md_files {
        let rel = path
            .strip_prefix(export_dir)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        let title = clean_notion_title(stem, &rel, &seen_titles);
        seen_titles.insert(title.to_ascii_lowercase());

        let raw_md =
            std::fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
        let (clean_md, ch_skip, rej_secs) =
            filter_sections_with_exclusions(&title, &raw_md, &config.import_exclude_headings);
        let had_secret_secs = !rej_secs.is_empty();
        report.changelog_sections_skipped += ch_skip;
        report.rejected_sections.extend(rej_secs);

        if clean_md.trim().is_empty() {
            report.rejected_notes.push(title.clone());
            if had_secret_secs {
                report.secret_skipped_notes.push(title);
            } else {
                report.empty_notes.push(title);
            }
            continue;
        }

        let base_title = hash_suffix_re()
            .replace(stem, "")
            .trim()
            .to_ascii_lowercase();
        let meta = meta_map.get(&base_title);
        let note_type = meta
            .map(|m| m.note_type.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "note".to_string());
        let tags = meta.map(|m| m.tags.clone()).unwrap_or_default();
        let extra_terms = meta.map(|m| m.extra_terms.clone()).unwrap_or_default();

        if validate_no_secrets(&title, &tags, "").is_err() {
            report.rejected_notes.push(title.clone());
            report.secret_skipped_notes.push(title);
            continue;
        }

        report.total_tokens_est += clean_md.len() / 4;
        let hash = compute_content_hash(&title, &note_type, &tags, &extra_terms, &clean_md);
        prepared.push(PreparedNote {
            title,
            note_type,
            tags,
            extra_terms,
            markdown: clean_md,
            hash,
        });
    }

    let present_titles: Vec<String> = prepared
        .iter()
        .map(|n| n.title.to_ascii_lowercase())
        .collect();

    if !apply {
        if config.db_path().exists() {
            let storage = Storage::open(&config.db_path())?;
            let existing = storage.get_import_state(user_id)?;
            for n in prepared {
                match existing.get(&n.title.to_ascii_lowercase()) {
                    Some((_, old_hash)) if old_hash == &n.hash => report.skipped.push(n.title),
                    Some(_) => report.updated.push(n.title),
                    None => report.added.push(n.title),
                }
            }
            let pres_set: HashSet<&str> = present_titles.iter().map(String::as_str).collect();
            for t in existing.keys() {
                if !pres_set.contains(t.as_str()) {
                    report.missing_in_export.push(t.clone());
                }
            }
        } else {
            for n in prepared {
                report.added.push(n.title);
            }
        }
        report.elapsed_secs = t0.elapsed().as_secs_f64();
        return Ok(report);
    }

    let owned_models;
    let engine = match models {
        Some(m) => m,
        None => {
            owned_models =
                ModelEngine::load_with_model(&config.model_cache_dir(), &config.embed_model)?;
            &owned_models
        }
    };
    let storage =
        Storage::open_with_model(&config.db_path(), &engine.model_name, engine.vector_dim)?;
    let existing = storage.get_import_state(user_id)?;

    for n in prepared {
        if let Some((_, old_hash)) = existing.get(&n.title.to_ascii_lowercase())
            && old_hash == &n.hash
        {
            report.skipped.push(n.title);
            continue;
        }

        let embedded = engine
            .chunk_and_embed_batched(
                n.title.clone(),
                n.markdown.clone(),
                config.target_chunk_tokens,
                config.chunk_context,
                config.embed_batch,
                config.embed_sort,
            )
            .await?;

        let new_chunks: Vec<NewChunk> = embedded
            .into_iter()
            .map(|(piece, vec)| {
                let fts_content = if config.chunk_context {
                    format!("{}\n{}", piece.context_line, piece.content)
                } else {
                    piece.content.clone()
                };
                NewChunk {
                    section: piece.section,
                    content: piece.content,
                    summary: piece.summary,
                    fts_content,
                    token_count: piece.token_count,
                    embedding: vec,
                }
            })
            .collect();

        let (_, updated) = storage.import_upsert_note(
            user_id,
            &n.title,
            &n.note_type,
            &n.tags,
            &n.extra_terms,
            &n.markdown,
            &n.hash,
            &new_chunks,
        )?;
        if updated {
            report.updated.push(n.title);
        } else {
            report.added.push(n.title);
        }
    }

    report.missing_in_export = storage.mark_missing_in_export(user_id, &present_titles)?;
    report.elapsed_secs = t0.elapsed().as_secs_f64();
    Ok(report)
}

pub fn run_audit(export_dir: &Path, exclude_headings: &[String]) -> Result<AuditReport, String> {
    if !export_dir.is_dir() {
        return Err(format!(
            "Export directory not found: {}",
            export_dir.display()
        ));
    }
    let meta_map = load_csv_metadata(export_dir, false);
    let mut md_files = Vec::new();
    collect_files(export_dir, "md", &mut md_files);
    md_files.sort();

    let mut report = AuditReport {
        total_md_files: md_files.len(),
        ..Default::default()
    };
    let mut seen_titles = HashSet::new();

    for path in &md_files {
        let rel = path
            .strip_prefix(export_dir)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        let title = clean_notion_title(stem, &rel, &seen_titles);
        seen_titles.insert(title.to_ascii_lowercase());

        let base_title = hash_suffix_re()
            .replace(stem, "")
            .trim()
            .to_ascii_lowercase();
        let tags = meta_map
            .get(&base_title)
            .map(|m| m.tags.clone())
            .unwrap_or_default();
        if let Err(reason) = validate_no_secrets(&title, &tags, "") {
            report.secret_notes.push((title.clone(), reason));
        }

        let raw_md =
            std::fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
        let (clean_md, ch_skip, rej_secs) =
            filter_sections_with_exclusions(&title, &raw_md, exclude_headings);
        report.excluded_sections_skipped += ch_skip;

        if !rej_secs.is_empty() {
            // Re-run section check to capture reason without storing any secret text
            for (t, h) in rej_secs {
                let mut reason = "secret pattern matched".to_string();
                let mut in_sec = h == "(intro)";
                let mut buf = String::new();
                for line in raw_md.lines() {
                    let trimmed = line.trim_start();
                    if trimmed.starts_with('#') {
                        let lvl = trimmed.chars().take_while(|&c| c == '#').count();
                        if (1..=6).contains(&lvl) {
                            let hd = trimmed[lvl..].trim();
                            if !hd.is_empty() {
                                if in_sec && !buf.is_empty() {
                                    break;
                                }
                                in_sec = hd == h;
                            }
                        }
                    }
                    if in_sec {
                        buf.push_str(line);
                        buf.push('\n');
                    }
                }
                if let Err(r) = validate_no_secrets("", &[], &buf) {
                    reason = r;
                }
                report.secret_sections.push((t, h, reason));
            }
        }
        if clean_md.trim().is_empty() {
            report.empty_after_filter.push(title);
        }
    }

    Ok(report)
}
