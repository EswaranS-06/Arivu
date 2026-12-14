use std::collections::{HashMap, HashSet};

use crate::models::one_line_summary;

/// Structured extraction result for Phase 1 RAG import.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ExtractedKnowledge {
    pub summary: String,
    pub key_facts: Vec<String>,
    pub decisions: Vec<String>,
    pub open_items: Vec<String>,
    pub next_step: String,
    pub change_log: Vec<String>,
    pub keywords: Vec<String>,
    pub cleaned_text: String,
}

/// Remove chat noise (timestamps, filler greetings, join/leave notices) and exact repeated lines.
pub fn clean_chat_noise_and_repeats(raw: &str) -> String {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out: Vec<String> = Vec::new();

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if out.last().is_some_and(|l: &String| !l.is_empty()) {
                out.push(String::new());
            }
            continue;
        }

        // Strip common leading chat timestamps like "[12:34]" or "12:34 PM -" or "2026-12-14 10:00:00"
        let stripped = strip_leading_timestamp(trimmed);
        let lower = stripped.to_ascii_lowercase();

        // Skip pure chat noise / filler lines
        if is_chat_noise(&lower) {
            continue;
        }

        // Drop exact repeats (normalized whitespace/case)
        let norm = lower.split_whitespace().collect::<Vec<_>>().join(" ");
        if norm.is_empty() || !seen.insert(norm) {
            continue;
        }

        out.push(stripped.to_string());
    }

    while out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }
    out.join("\n")
}

fn strip_leading_timestamp(s: &str) -> &str {
    let s = s.trim();
    // [12:34] or [12:34:56] or [2026-12-14 12:34]
    if s.starts_with('[')
        && let Some(end) = s.find(']')
        && end <= 24
    {
        let inside = &s[1..end];
        if inside.chars().any(|c| c.is_ascii_digit()) && inside.contains(':') {
            return s[end + 1..].trim_start_matches([' ', '-', ':']);
        }
    }
    // HH:MM or HH:MM:SS at start
    let bytes = s.as_bytes();
    if bytes.len() >= 5
        && bytes[0].is_ascii_digit()
        && bytes[1].is_ascii_digit()
        && bytes[2] == b':'
        && bytes[3].is_ascii_digit()
        && bytes[4].is_ascii_digit()
    {
        let rest = &s[5..];
        let rest = rest
            .trim_start_matches(|c: char| c.is_ascii_digit() || c == ':')
            .trim_start();
        let rest_lower = rest.to_ascii_lowercase();
        if rest_lower.starts_with("am ") || rest_lower.starts_with("pm ") {
            return rest[3..].trim_start_matches([' ', '-', ':']);
        }
        if let Some(stripped) = rest.strip_prefix('-') {
            return stripped.trim_start();
        }
    }
    s
}

fn is_chat_noise(lower: &str) -> bool {
    const NOISE_EXACT: &[&str] = &[
        "hi",
        "hello",
        "hey",
        "thanks",
        "thank you",
        "thx",
        "ty",
        "ok",
        "okay",
        "k",
        "sure",
        "got it",
        "sounds good",
        "lol",
        "haha",
        "hahaha",
        "+1",
        "np",
        "no problem",
        "bye",
        "goodbye",
        "ping",
    ];
    let clean = lower.trim_end_matches(['!', '.', '?', ',']);
    if NOISE_EXACT.contains(&clean) {
        return true;
    }
    if lower.ends_with("joined the channel")
        || lower.ends_with("left the channel")
        || lower.ends_with("is typing...")
        || lower == "typing..."
    {
        return true;
    }
    false
}

/// Extract structured knowledge (Summary, Key facts, Decisions, Open items, Next step, Keywords)
/// from cleaned text.
pub fn extract_knowledge(title: &str, cleaned_text: &str) -> ExtractedKnowledge {
    let summary = one_line_summary(cleaned_text, title, 220);
    let mut key_facts = Vec::new();
    let mut decisions = Vec::new();
    let mut open_items = Vec::new();
    let mut next_step = String::new();

    for line in cleaned_text.lines() {
        let trimmed = line.trim().trim_start_matches(['-', '*', '•']).trim();
        if trimmed.len() < 4 || trimmed.starts_with('#') {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();

        if lower.contains("next step")
            || lower.starts_with("next:")
            || lower.starts_with("action:")
            || lower.contains("follow up")
            || lower.contains("plan to ")
        {
            if next_step.is_empty() {
                next_step = trimmed.to_string();
            } else {
                open_items.push(trimmed.to_string());
            }
            continue;
        }

        if lower.contains("decided")
            || lower.contains("decision:")
            || lower.contains("agreed")
            || lower.contains("approved")
            || lower.contains("will use ")
            || lower.contains("switched to ")
            || lower.contains("chosen ")
        {
            decisions.push(trimmed.to_string());
            continue;
        }

        if trimmed.ends_with('?')
            || lower.contains("todo")
            || lower.contains("fixme")
            || lower.starts_with("open:")
            || lower.starts_with("question:")
            || lower.contains("need to check")
            || lower.contains("pending")
            || lower.contains("blocked")
        {
            open_items.push(trimmed.to_string());
            continue;
        }

        // Key facts: lines with numbers, dates, key-value colons, or informative length
        if trimmed.chars().any(|c| c.is_ascii_digit())
            || trimmed.contains(':')
            || trimmed.len() >= 24
        {
            key_facts.push(trimmed.to_string());
        }
    }

    if key_facts.is_empty() && !summary.is_empty() {
        key_facts.push(summary.clone());
    }
    key_facts.truncate(8);
    decisions.truncate(6);
    open_items.truncate(6);

    let keywords = extract_keywords(title, cleaned_text, 6);

    ExtractedKnowledge {
        summary,
        key_facts,
        decisions,
        open_items,
        next_step,
        change_log: vec!["Initial import".to_string()],
        keywords,
        cleaned_text: cleaned_text.to_string(),
    }
}

/// Extract top keywords for tagging and linking.
pub fn extract_keywords(title: &str, text: &str, max_kw: usize) -> Vec<String> {
    const STOP: &[&str] = &[
        "the", "and", "for", "that", "this", "with", "from", "have", "will", "are", "was", "were",
        "been", "being", "into", "about", "after", "before", "when", "where", "which", "their",
        "there", "these", "those", "your", "they", "them", "then", "than", "also", "just", "only",
        "more", "some", "such", "very", "what", "how", "who", "why", "can", "could", "would",
        "should", "not", "but", "all", "any", "each", "other", "our", "out", "use", "using",
        "used", "note", "notes", "imported",
    ];
    let mut counts: HashMap<String, usize> = HashMap::new();
    for word in title.split(|c: char| !c.is_alphanumeric() && c != '-' && c != '_') {
        let w = word.to_ascii_lowercase();
        if w.len() >= 3 && !STOP.contains(&w.as_str()) {
            *counts.entry(w).or_insert(0) += 3;
        }
    }
    for word in text.split(|c: char| !c.is_alphanumeric() && c != '-' && c != '_') {
        let w = word.to_ascii_lowercase();
        if w.len() >= 4 && !STOP.contains(&w.as_str()) {
            *counts.entry(w).or_insert(0) += 1;
        }
    }
    let mut pairs: Vec<(String, usize)> = counts.into_iter().collect();
    pairs.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    pairs.into_iter().take(max_kw).map(|(w, _)| w).collect()
}

/// Compare existing note body with new body to detect changed facts (`old -> new`).
/// Newest wins; returns change log entries.
pub fn detect_fact_changes(existing_body: &str, new_body: &str) -> Vec<String> {
    let mut old_kv: HashMap<String, String> = HashMap::new();
    for line in existing_body.lines() {
        if let Some((k, v)) = parse_fact_kv(line) {
            old_kv.insert(k, v);
        }
    }
    let mut changes = Vec::new();
    for line in new_body.lines() {
        if let Some((k, new_v)) = parse_fact_kv(line)
            && let Some(old_v) = old_kv.get(&k)
            && old_v != &new_v
        {
            changes.push(format!("{k}: {old_v} -> {new_v}"));
        }
    }
    changes
}

fn parse_fact_kv(line: &str) -> Option<(String, String)> {
    let trimmed = line.trim().trim_start_matches(['-', '*', '•']).trim();
    let (k, v) = trimmed.split_once(':')?;
    let k_clean = k.trim().to_ascii_lowercase();
    let v_clean = v.trim().to_string();
    if k_clean.len() >= 2 && k_clean.len() <= 40 && !v_clean.is_empty() && !k_clean.contains("http")
    {
        Some((k_clean, v_clean))
    } else {
        None
    }
}

/// Format structured knowledge + full cleaned text into the final note markdown.
pub fn format_structured_note(ek: &ExtractedKnowledge) -> String {
    let mut out = String::new();
    out.push_str("## Summary\n");
    out.push_str(&ek.summary);
    out.push_str("\n\n");

    if !ek.key_facts.is_empty() {
        out.push_str("## Key facts\n");
        for f in &ek.key_facts {
            out.push_str("- ");
            out.push_str(f);
            out.push('\n');
        }
        out.push('\n');
    }

    if !ek.decisions.is_empty() {
        out.push_str("## Decisions\n");
        for d in &ek.decisions {
            out.push_str("- ");
            out.push_str(d);
            out.push('\n');
        }
        out.push('\n');
    }

    if !ek.open_items.is_empty() {
        out.push_str("## Open items\n");
        for o in &ek.open_items {
            out.push_str("- ");
            out.push_str(o);
            out.push('\n');
        }
        out.push('\n');
    }

    if !ek.next_step.is_empty() {
        out.push_str("## Next step\n");
        out.push_str(&ek.next_step);
        out.push_str("\n\n");
    }

    if !ek.change_log.is_empty() {
        out.push_str("## Change log\n");
        for c in &ek.change_log {
            out.push_str("- ");
            out.push_str(c);
            out.push('\n');
        }
        out.push('\n');
    }

    out.push_str("## Full cleaned text\n");
    out.push_str(&ek.cleaned_text);
    out
}

/// Phase 2: Compact memory across multiple notes into a target character budget.
/// - Drops repeats & outdated facts (later/newer notes win for `key: value` facts)
/// - Ranks sentences by importance (decisions, next steps, names/numbers/dates, query match)
/// - Never cuts mid-sentence
pub fn compact_notes(
    notes: &[(i64, String, String)], // (id, title, body)
    target_chars: usize,
    query: Option<&str>,
) -> (String, usize) {
    let target = target_chars.clamp(200, 50_000);
    let query_terms: Vec<String> = query
        .unwrap_or("")
        .split_whitespace()
        .map(|w| w.to_ascii_lowercase())
        .filter(|w| w.len() >= 3)
        .collect();

    // Collect sentences with scores, deduplicating and keeping newest for key:value facts
    let mut seen_norm: HashSet<String> = HashSet::new();
    let mut kv_latest: HashMap<String, usize> = HashMap::new();
    let mut candidates: Vec<(usize, i32, String)> = Vec::new(); // (order, score, sentence)
    let mut dropped_repeats = 0usize;

    for (_id, title, body) in notes {
        for raw_line in body.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with("## ") {
                continue;
            }
            for sent in split_sentences(line) {
                let s = sent.trim();
                if s.len() < 4 {
                    continue;
                }
                let norm = s
                    .to_ascii_lowercase()
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                if !seen_norm.insert(norm) {
                    dropped_repeats += 1;
                    continue;
                }

                let score = score_sentence(s, title, &query_terms);
                let idx = candidates.len();
                if let Some((k, _)) = parse_fact_kv(s) {
                    if let Some(&prev_idx) = kv_latest.get(&k) {
                        // Mark older fact as outdated by giving it negative score
                        candidates[prev_idx].1 = -100;
                        dropped_repeats += 1;
                    }
                    kv_latest.insert(k, idx);
                }
                candidates.push((idx, score, s.to_string()));
            }
        }
    }

    // Filter out outdated facts and sort by score descending, then original order
    candidates.retain(|(_, score, _)| *score > -50);
    candidates.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    // Greedily pack complete sentences within target_chars, preserving selected order
    let mut selected: Vec<(usize, String)> = Vec::new();
    let mut used = 0usize;
    for (orig_idx, _score, sent) in candidates {
        let addition = if selected.is_empty() {
            sent.len()
        } else {
            sent.len() + 1 // newline
        };
        if used + addition <= target {
            used += addition;
            selected.push((orig_idx, sent));
        }
    }

    // Restore original narrative order
    selected.sort_by_key(|(idx, _)| *idx);
    let result = selected
        .into_iter()
        .map(|(_, s)| s)
        .collect::<Vec<_>>()
        .join("\n");

    (result, dropped_repeats)
}

fn split_sentences(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let chars: Vec<char> = line.chars().collect();
    for i in 0..chars.len() {
        let c = chars[i];
        current.push(c);
        if (c == '.' || c == '!' || c == '?')
            && (i + 1 == chars.len() || chars[i + 1].is_whitespace())
        {
            let trimmed = current.trim().to_string();
            if !trimmed.is_empty() {
                out.push(trimmed);
            }
            current.clear();
        }
    }
    let rem = current.trim().to_string();
    if !rem.is_empty() {
        out.push(rem);
    }
    out
}

fn score_sentence(s: &str, _title: &str, query_terms: &[String]) -> i32 {
    let lower = s.to_ascii_lowercase();
    let mut score = 10;

    // Decisions & next steps are highest priority
    if lower.contains("decided")
        || lower.contains("decision")
        || lower.contains("agreed")
        || lower.contains("approved")
    {
        score += 40;
    }
    if lower.contains("next step") || lower.starts_with("next:") || lower.starts_with("action:") {
        score += 35;
    }
    // Numbers, dates, names (capitalized words mid-sentence)
    if s.chars().any(|c| c.is_ascii_digit()) {
        score += 20;
    }
    if s.split_whitespace()
        .skip(1)
        .any(|w| w.chars().next().is_some_and(|c| c.is_ascii_uppercase()))
    {
        score += 15;
    }
    // Query relevance
    for qt in query_terms {
        if lower.contains(qt) {
            score += 25;
        }
    }
    score
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_chat_noise_and_exact_repeats_works() {
        let raw = "[12:34] hi\n[12:35] Alice: Deploy target is port 8080.\n12:36 PM - ok\nAlice: Deploy target is port 8080.\nThanks!\n";
        let cleaned = clean_chat_noise_and_repeats(raw);
        assert_eq!(cleaned, "Alice: Deploy target is port 8080.");
    }

    #[test]
    fn extract_knowledge_and_fact_changes() {
        let text = "Decided to use PostgreSQL 16 for primary storage.\nPort: 5432\nNeed to check backup retention?\nNext step: Run migration script on Friday.";
        let ek = extract_knowledge("Database Migration", text);
        assert!(!ek.summary.is_empty());
        assert!(ek.decisions.iter().any(|d| d.contains("PostgreSQL 16")));
        assert!(ek.open_items.iter().any(|o| o.contains("backup retention")));
        assert!(ek.next_step.contains("migration script"));
        assert!(!ek.keywords.is_empty());

        let changes = detect_fact_changes("Port: 5432\nOwner: Alice", "Port: 6432\nOwner: Alice");
        assert_eq!(changes, vec!["port: 5432 -> 6432".to_string()]);
    }

    #[test]
    fn compact_notes_respects_budget_and_drops_outdated() {
        let notes = vec![
            (
                1,
                "Old".to_string(),
                "Port: 5432.\nWe decided to use Redis.\nWe decided to use Redis.".to_string(),
            ),
            (
                2,
                "New".to_string(),
                "Port: 6432.\nNext step: Deploy on 2026-12-15 with Bob.".to_string(),
            ),
        ];
        let (out, dropped) = compact_notes(&notes, 1500, Some("Deploy"));
        assert!(dropped >= 2);
        assert!(out.contains("Port: 6432."));
        assert!(!out.contains("Port: 5432."));
        assert!(out.contains("Next step: Deploy on 2026-12-15 with Bob."));
        assert!(out.len() <= 1500);
    }
}
