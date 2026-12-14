use crate::config::AppConfig;
use crate::models::ModelEngine;
use crate::secrets::mask_and_validate_note;
use crate::storage::Storage;
use crate::vector_store::QdrantStore;
use rmcp::{
    ErrorData as McpError, ServerHandler,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{CallToolResult, ContentBlock, ServerCapabilities, ServerConfig},
    schemars, tool, tool_handler, tool_router,
};
use serde::Deserialize;
use std::collections::HashSet;
use std::sync::Arc;

#[derive(Clone)]
pub struct MemoryService {
    pub storage: Arc<Storage>,
    pub models: Arc<ModelEngine>,
    pub config: Arc<AppConfig>,
    pub qdrant: Option<Arc<QdrantStore>>,
    #[allow(dead_code)]
    tool_router: ToolRouter<Self>,
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
pub struct ManualLinkInput {
    pub to_id: i64,
    #[serde(default = "default_link_kind")]
    pub kind: String,
}

fn default_link_kind() -> String {
    "related".to_string()
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
pub struct SaveParams {
    pub title: String,
    pub markdown: String,
    #[serde(rename = "type")]
    pub note_type: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    #[schemars(with = "i64")]
    pub id: Option<i64>,
    #[serde(default)]
    #[schemars(with = "i64")]
    pub supersedes: Option<i64>,
    #[serde(default)]
    #[schemars(with = "String")]
    pub source: Option<String>,
    #[serde(default)]
    #[schemars(with = "String")]
    pub mode: Option<String>,
    #[serde(default)]
    #[schemars(with = "String")]
    pub section: Option<String>,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    #[schemars(with = "String")]
    pub next_step: Option<String>,
    #[serde(default)]
    #[schemars(with = "String")]
    pub work_status: Option<String>,
    #[serde(default)]
    #[schemars(with = "bool")]
    pub needs_review: Option<bool>,
    #[serde(default)]
    #[schemars(with = "String")]
    pub created_by: Option<String>,
    #[serde(default)]
    #[schemars(with = "String")]
    pub updated_by: Option<String>,
    #[serde(default)]
    #[schemars(with = "Vec<serde_json::Value>")]
    pub links: Vec<ManualLinkInput>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SearchParams {
    pub query: String,
    #[serde(default = "default_search_limit")]
    pub limit: usize,
}

fn default_search_limit() -> usize {
    5
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
pub struct GetParams {
    pub id: i64,
    #[serde(default)]
    #[schemars(with = "String")]
    pub section: Option<String>,
    #[serde(default)]
    #[schemars(with = "bool")]
    pub include_source: Option<bool>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct RecentParams {
    #[serde(default = "default_recent_limit")]
    pub limit: usize,
}

fn default_recent_limit() -> usize {
    10
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ForgetParams {
    pub id: i64,
}

#[tool_router]
impl MemoryService {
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
            tool_router: Self::tool_router(),
        }
    }

    #[tool(description = "Save/update note.")]
    pub async fn memory_save(
        &self,
        Parameters(p): Parameters<SaveParams>,
    ) -> Result<CallToolResult, McpError> {
        let title = p.title.trim();
        let note_type = p.note_type.trim();
        let source_raw = p.source.as_deref().map(str::trim).unwrap_or("unknown");
        let source = if source_raw.is_empty() {
            "unknown"
        } else {
            source_raw
        };
        if title.contains('\0')
            || note_type.contains('\0')
            || p.markdown.contains('\0')
            || source.contains('\0')
            || p.tags.iter().any(|t| t.contains('\0'))
        {
            return Err(McpError::invalid_params("Null bytes are not allowed", None));
        }
        if title.is_empty() || title.len() > self.config.max_title_bytes {
            return Err(McpError::invalid_params("Invalid title length", None));
        }
        if note_type.is_empty() || note_type.len() > 64 {
            return Err(McpError::invalid_params("Invalid note type", None));
        }
        if source.len() > 200 {
            return Err(McpError::invalid_params(
                "Invalid source length (max 200)",
                None,
            ));
        }
        if p.markdown.trim().is_empty() || p.markdown.len() > self.config.max_markdown_bytes {
            return Err(McpError::invalid_params("Invalid markdown length", None));
        }
        if p.tags.len() > self.config.max_tags_count {
            return Err(McpError::invalid_params("Too many tags", None));
        }
        let masked = mask_and_validate_note(title, &p.tags, &p.markdown, p.source.as_deref())
            .map_err(|msg| McpError::invalid_params(msg, None))?;
        let title = masked.title.as_str();
        let tags = masked.tags;
        let mut markdown = masked.markdown;
        let source = masked.source.as_deref().unwrap_or(source);
        let edit_mode = p
            .mode
            .as_deref()
            .unwrap_or("replace")
            .trim()
            .to_ascii_lowercase();
        if edit_mode == "append" || edit_mode == "section" {
            let existing = if let Some(id) = p.id {
                self.storage
                    .get_note_for_user(&self.config.user_id, id, None, false)
                    .map_err(|e| McpError::invalid_params(e, None))?
            } else {
                None
            };
            if let Some(existing_note) = existing {
                if edit_mode == "append" {
                    markdown = format!(
                        "{}\n\n{}",
                        existing_note.markdown.trim_end(),
                        markdown.trim_start()
                    );
                } else {
                    let sec_name = p.section.as_deref().unwrap_or("").trim();
                    if sec_name.is_empty() {
                        return Err(McpError::invalid_params(
                            format!(
                                "section is required for mode=section. Available headings: {:?}",
                                list_headings(&existing_note.markdown)
                            ),
                            None,
                        ));
                    }
                    markdown = replace_section(&existing_note.markdown, sec_name, &markdown)
                        .map_err(|e| McpError::invalid_params(e, None))?;
                }
            } else if edit_mode == "section" {
                return Err(McpError::invalid_params(
                    "Note id is required for mode=section",
                    None,
                ));
            }
        } else if edit_mode != "replace" {
            return Err(McpError::invalid_params(
                format!(
                    "Invalid mode '{}'; expected replace, append, or section",
                    edit_mode
                ),
                None,
            ));
        }
        let _mask_notice = if masked.masked_count > 0 {
            Some(format!(
                "Masked {} secret(s) ({})",
                masked.masked_count,
                masked.masked_types.join(", ")
            ))
        } else {
            None
        };

        let include_ctx = self.config.chunk_context;
        let embedded = self
            .models
            .chunk_and_embed_batched(
                title.to_string(),
                markdown.clone(),
                self.config.target_chunk_tokens,
                include_ctx,
                self.config.embed_batch,
                self.config.embed_sort,
            )
            .await
            .map_err(|e| McpError::internal_error(e, None))?;

        let mut status = if source == "unknown" {
            "draft"
        } else {
            "canonical"
        };
        let mut notice: Option<String> = None;

        if p.id.is_none()
            && p.supersedes.is_none()
            && self.qdrant.is_none()
            && !self
                .storage
                .has_active_title(&self.config.user_id, title)
                .map_err(|e| McpError::internal_error(e, None))?
        {
            let vec_refs: Vec<&[f32]> = embedded.iter().map(|(_, v)| v.as_slice()).collect();
            let sim_hits = self
                .storage
                .find_similar_active_notes(&self.config.user_id, &vec_refs, 5)
                .map_err(|e| McpError::internal_error(e, None))?;
            if let Some((top_id, _, top_sim)) = sim_hits.first() {
                if *top_sim >= self.config.dup_sim_threshold {
                    return Ok(CallToolResult::success(vec![ContentBlock::text(format!(
                        "Similar to {top_id}. Use update."
                    ))]));
                }
                if *top_sim >= self.config.conflict_sim_threshold {
                    let conflict_ids: Vec<String> = sim_hits
                        .iter()
                        .filter(|(_, _, s)| *s >= self.config.conflict_sim_threshold)
                        .take(3)
                        .map(|(id, _, _)| id.to_string())
                        .collect();
                    status = "draft";
                    notice = Some(format!(
                        "Possible conflict with {}",
                        conflict_ids.join(", ")
                    ));
                }
            }
        }

        let new_chunks: Vec<crate::storage::NewChunk> = embedded
            .into_iter()
            .map(|(piece, vec)| {
                let fts_content = if include_ctx {
                    format!("{}\n{}", piece.context_line, piece.content)
                } else {
                    piece.content.clone()
                };
                crate::storage::NewChunk {
                    section: piece.section,
                    content: piece.content,
                    summary: piece.summary,
                    fts_content,
                    token_count: piece.token_count,
                    embedding: vec,
                }
            })
            .collect();

        let write_sqlite_vec = self.qdrant.is_none();
        let res = self
            .storage
            .save_note_with_meta(
                &self.config.user_id,
                p.id,
                title,
                note_type,
                &tags,
                &markdown,
                &new_chunks,
                write_sqlite_vec,
                status,
                source,
                p.supersedes,
                None,
                None,
                notice,
            )
            .map_err(|e| McpError::invalid_params(e, None))?;

        let first_vec_opt: Option<Vec<f32>> = new_chunks.first().map(|c| c.embedding.to_vec());
        if let Some(ref qdrant) = self.qdrant {
            if !res.deleted_chunk_ids.is_empty() {
                qdrant
                    .delete_chunks(&res.deleted_chunk_ids)
                    .await
                    .map_err(|e| McpError::internal_error(e, None))?;
            }
            let pairs: Vec<(i64, crate::storage::NewChunk)> = res
                .inserted_chunk_ids
                .iter()
                .copied()
                .zip(new_chunks.into_iter())
                .collect();
            qdrant
                .upsert_chunks(&self.config.user_id, res.id, &pairs)
                .await
                .map_err(|e| McpError::internal_error(e, None))?;
        }

        if !p.aliases.is_empty() {
            self.storage
                .upsert_lookup_words(&self.config.user_id, title, &p.aliases, res.id)
                .map_err(|e| McpError::internal_error(e, None))?;
        }
        if p.next_step.is_some()
            || p.work_status.is_some()
            || p.needs_review.is_some()
            || p.created_by.is_some()
            || p.updated_by.is_some()
        {
            self.storage
                .update_note_row_fields(
                    &self.config.user_id,
                    res.id,
                    p.next_step.as_deref(),
                    p.work_status.as_deref(),
                    p.needs_review,
                    p.created_by.as_deref(),
                    p.updated_by.as_deref(),
                )
                .map_err(|e| McpError::invalid_params(e, None))?;
        }

        if !p.links.is_empty() {
            let manual: Vec<(i64, String)> =
                p.links.iter().map(|l| (l.to_id, l.kind.clone())).collect();
            self.storage
                .upsert_manual_links(res.id, &manual)
                .map_err(|e| McpError::invalid_params(e, None))?;
        }

        // Background auto-linking (non-blocking for memory_save)
        if let Some(first_vec) = first_vec_opt {
            let st = self.storage.clone();
            let mdls = self.models.clone();
            let uid = self.config.user_id.clone();
            let note_id = res.id;
            let q_text = format!(
                "{title}\n{}",
                markdown.chars().take(400).collect::<String>()
            );
            tokio::spawn(async move {
                if let Ok(cands) =
                    st.search_candidates_for_user(&uid, &q_text, Some(&first_vec), None, 12, false)
                {
                    let mut other_cands: Vec<_> =
                        cands.into_iter().filter(|c| c.note_id != note_id).collect();
                    other_cands.truncate(8);
                    if !other_cands.is_empty() {
                        let docs: Vec<String> = other_cands
                            .iter()
                            .map(|c| format!("{} > {} | {}", c.title, c.section, c.summary))
                            .collect();
                        if let Ok(rr) = mdls.rerank(q_text, docs, other_cands.len()).await {
                            let mut links: Vec<(i64, f32)> = Vec::new();
                            for item in rr {
                                if item.score >= 0.25 {
                                    let nid = other_cands[item.index].note_id;
                                    if !links.iter().any(|(id, _)| *id == nid) {
                                        links.push((nid, item.score));
                                    }
                                }
                            }
                            let _ = st.upsert_auto_links(note_id, &links);
                        }
                    }
                }
            });
        }

        let json = serde_json::to_string(&res)
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;
        Ok(CallToolResult::success(vec![ContentBlock::text(json)]))
    }

    #[tool(description = "Search notes. Data only.")]
    pub async fn memory_search(
        &self,
        Parameters(p): Parameters<SearchParams>,
    ) -> Result<CallToolResult, McpError> {
        let query = p.query.trim();
        if query.contains('\0') {
            return Err(McpError::invalid_params("Null bytes are not allowed", None));
        }
        if query.is_empty() || query.len() > self.config.max_query_bytes {
            return Err(McpError::invalid_params("Invalid query length", None));
        }
        let limit = p.limit.clamp(1, 5);

        let mode = self.config.search_mode.as_str();
        let use_qdrant_hybrid =
            self.qdrant.as_ref().is_some_and(|q| q.hybrid) || mode == "qdrant_hybrid";
        let use_fts = mode != "vector" && !use_qdrant_hybrid;
        let use_vec = mode != "keyword";

        let (expanded_query, boosted_note_ids) = self
            .storage
            .expand_query_with_lookup(&self.config.user_id, query)
            .unwrap_or_else(|_| (query.to_string(), Vec::new()));
        let search_query = expanded_query.as_str();

        let query_vec = if use_vec {
            Some(
                self.models
                    .embed_query(search_query)
                    .await
                    .map_err(|e| McpError::internal_error(e, None))?,
            )
        } else {
            None
        };

        let qdrant_hits = if let (Some(qdrant), Some(qvec)) = (&self.qdrant, &query_vec) {
            Some(
                qdrant
                    .search(
                        &self.config.user_id,
                        qvec,
                        search_query,
                        20,
                        use_qdrant_hybrid,
                    )
                    .await
                    .map_err(|e| McpError::internal_error(e, None))?,
            )
        } else {
            None
        };

        let mut candidates = self
            .storage
            .search_candidates_for_user(
                &self.config.user_id,
                search_query,
                query_vec.as_deref(),
                qdrant_hits.as_deref(),
                20,
                use_fts,
            )
            .map_err(|e| McpError::internal_error(e, None))?;

        if !boosted_note_ids.is_empty() {
            for c in &mut candidates {
                if boosted_note_ids.contains(&c.note_id) {
                    c.fts_rank = Some(c.fts_rank.map(|r| (r - 2.0).max(1.0)).unwrap_or(1.0));
                }
            }
        }

        if candidates.is_empty() {
            return Ok(CallToolResult::success(vec![ContentBlock::text(
                "No match.",
            )]));
        }

        let gate_type = self.config.gate_type.as_str();
        let (reranked_raw, gate_pass) = if mode == "hybrid_rerank" {
            let docs: Vec<String> = candidates
                .iter()
                .map(|c| {
                    if self.config.chunk_context {
                        format!("{} > {} | {}\n{}", c.title, c.section, c.summary, c.content)
                    } else {
                        c.content.clone()
                    }
                })
                .collect();
            let mut rr = self
                .models
                .rerank(query.to_string(), docs, candidates.len())
                .await
                .map_err(|e| McpError::internal_error(e, None))?;
            let mut alias_hit = false;
            if !boosted_note_ids.is_empty() {
                for r in &mut rr {
                    if boosted_note_ids.contains(&candidates[r.index].note_id) {
                        r.score = (r.score + 0.5).max(self.config.low_match_threshold);
                        alias_hit = true;
                    }
                }
                if alias_hit {
                    rr.sort_by(|a, b| {
                        b.score
                            .partial_cmp(&a.score)
                            .unwrap_or(std::cmp::Ordering::Equal)
                    });
                }
            }
            let top = rr.first().map(|r| r.score).unwrap_or(f32::NEG_INFINITY);
            (rr, top >= self.config.low_match_threshold)
        } else if mode == "qmd_blend"
            || mode == "hybrid_gate"
            || (mode == "hybrid" && gate_type != "raw")
        {
            let ret_all = score_without_rerank(&candidates, "hybrid", candidates.len());
            if mode == "hybrid" && (gate_type == "g0" || gate_type.starts_with("g4")) {
                let pass = if gate_type == "g0" {
                    true
                } else {
                    let f = compute_query_features(query, &candidates, &ret_all);
                    eval_cheap_gate(gate_type, &f, &self.config)
                };
                (ret_all, pass)
            } else {
                let docs: Vec<String> = candidates
                    .iter()
                    .map(|c| {
                        if self.config.chunk_context {
                            format!("{} > {} | {}\n{}", c.title, c.section, c.summary, c.content)
                        } else {
                            c.content.clone()
                        }
                    })
                    .collect();
                let rr_all = self
                    .models
                    .rerank(query.to_string(), docs, candidates.len())
                    .await
                    .map_err(|e| McpError::internal_error(e, None))?;
                let mut logits: Vec<f32> = rr_all.iter().map(|r| r.score).collect();
                logits.sort_by(|a, b| a.total_cmp(b));
                let max_rr = logits.last().copied().unwrap_or(f32::NEG_INFINITY);
                let median_rr = if logits.is_empty() {
                    0.0
                } else {
                    logits[logits.len() / 2]
                };
                let top_rrf = ret_all.first().map(|r| r.score).unwrap_or(0.0);

                let pass = match gate_type {
                    "g0" => true,
                    "g1" => {
                        let sig = 1.0 / (1.0 + (-max_rr).exp());
                        sig >= self.config.low_match_threshold
                    }
                    "g2" => (max_rr - median_rr) >= self.config.low_match_threshold,
                    "g3" => {
                        top_rrf >= self.config.gate_x && max_rr >= self.config.low_match_threshold
                    }
                    _ => max_rr >= self.config.low_match_threshold,
                };

                if mode == "hybrid_gate" || mode == "hybrid" {
                    (ret_all, pass)
                } else {
                    let max_ret = ret_all.first().map(|r| r.score).unwrap_or(1.0).max(1e-6);
                    let mut rr_map = vec![0.0f32; candidates.len()];
                    for r in &rr_all {
                        rr_map[r.index] = 1.0 / (1.0 + (-r.score).exp());
                    }
                    let mut blended: Vec<crate::models::RerankedItem> = ret_all
                        .iter()
                        .enumerate()
                        .map(|(rank0, r)| {
                            let ret_norm = r.score / max_ret;
                            let rr_norm = rr_map[r.index];
                            let (w_ret, w_rr) = if rank0 < 3 {
                                (0.75, 0.25)
                            } else if rank0 < 10 {
                                (0.60, 0.40)
                            } else {
                                (0.40, 0.60)
                            };
                            crate::models::RerankedItem {
                                index: r.index,
                                score: w_ret * ret_norm + w_rr * rr_norm,
                            }
                        })
                        .collect();
                    blended.sort_by(|a, b| b.score.total_cmp(&a.score));
                    (blended, pass)
                }
            }
        } else {
            let rr = score_without_rerank(&candidates, mode, candidates.len());
            let top = rr.first().map(|r| r.score).unwrap_or(f32::NEG_INFINITY);
            (rr, top >= self.config.low_match_threshold)
        };

        // Dedupe by note_id (keep highest-scored chunk per note) up to limit
        let mut seen_notes = HashSet::new();
        let mut reranked = Vec::with_capacity(limit);
        for r in reranked_raw {
            if let Some(c) = candidates.get(r.index)
                && seen_notes.insert(c.note_id)
            {
                reranked.push(r);
                if reranked.len() >= limit {
                    break;
                }
            }
        }

        if reranked.is_empty() || !gate_pass {
            if self.config.gate_soft {
                let top_hit = reranked.iter().find_map(|r| candidates.get(r.index));
                let msg = match top_hit {
                    None => "No match.".to_string(),
                    Some(c) => {
                        let raw_snip = if c.summary.is_empty() {
                            crate::models::one_line_summary(&c.content, &c.section, 70)
                        } else {
                            c.summary.clone()
                        };
                        let snip: String = raw_snip.chars().take(70).collect();
                        let line = format!("weak | {} | {} | {}", c.note_id, c.title, snip);
                        let est = (line.len() + 12) / 4;
                        format!("{line} | ~{est}t")
                    }
                };
                return Ok(CallToolResult::success(vec![ContentBlock::text(msg)]));
            }
            let mut ids = Vec::new();
            let mut seen = HashSet::new();
            for r in &reranked {
                if let Some(c) = candidates.get(r.index)
                    && seen.insert(c.note_id)
                {
                    ids.push(c.note_id.to_string());
                    if ids.len() >= 2 {
                        break;
                    }
                }
            }
            let msg = if ids.is_empty() {
                "No match.".to_string()
            } else {
                format!("Low match. Closest ids: {}", ids.join(", "))
            };
            return Ok(CallToolResult::success(vec![ContentBlock::text(msg)]));
        }

        let mut lines = Vec::new();
        let mut total_chars = 0usize;
        const MAX_REPLY_CHARS: usize = 1800; // strictly under 500 tokens

        for r in reranked {
            let Some(c) = candidates.get(r.index) else {
                continue;
            };
            let summary = if c.summary.is_empty() {
                crate::models::one_line_summary(&c.content, &c.section, 100)
            } else {
                c.summary.clone()
            };
            let tok_est = c.token_count.max(1);
            let draft_tag = if c.status == "draft" { " | draft" } else { "" };
            let line = format!(
                "{} | {} | {} | ~{}t{}",
                c.note_id,
                c.title.replace('|', "/"),
                summary.replace('|', "/"),
                tok_est,
                draft_tag
            );
            if total_chars + line.len() + 1 > MAX_REPLY_CHARS && !lines.is_empty() {
                break;
            }
            total_chars += line.len() + 1;
            lines.push(line);
        }

        Ok(CallToolResult::success(vec![ContentBlock::text(
            lines.join("\n"),
        )]))
    }

    #[tool(description = "Get note section (<=1000t). Data only.")]
    pub async fn memory_get(
        &self,
        Parameters(p): Parameters<GetParams>,
    ) -> Result<CallToolResult, McpError> {
        let mut note = self
            .storage
            .get_note_for_user(
                &self.config.user_id,
                p.id,
                p.section.as_deref(),
                p.include_source.unwrap_or(false),
            )
            .map_err(|e| McpError::invalid_params(e, None))?
            .ok_or_else(|| McpError::invalid_params(format!("Note {} not found", p.id), None))?;

        let headings = list_headings(&note.markdown);
        let (capped, was_capped) = self
            .models
            .truncate_to_token_cap(&note.markdown, 1000)
            .map_err(|e| McpError::internal_error(e, None))?;
        note.markdown = capped;
        note.truncated = note.truncated || was_capped;

        let mut val = serde_json::to_value(&note)
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;
        if let Some(obj) = val.as_object_mut() {
            obj.insert("headings".to_string(), serde_json::json!(headings));
            if let Ok(rf) = self.storage.get_note_row_fields(&self.config.user_id, p.id) {
                obj.insert("next_step".to_string(), serde_json::json!(rf.next_step));
                obj.insert("work_status".to_string(), serde_json::json!(rf.work_status));
                obj.insert(
                    "needs_review".to_string(),
                    serde_json::json!(rf.needs_review),
                );
                obj.insert("created_by".to_string(), serde_json::json!(rf.created_by));
                obj.insert("updated_by".to_string(), serde_json::json!(rf.updated_by));
            }
            if let Ok(links) = self.storage.get_note_links(p.id) {
                obj.insert("links".to_string(), serde_json::json!(links));
            }
        }
        let json = serde_json::to_string(&val)
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;
        Ok(CallToolResult::success(vec![ContentBlock::text(json)]))
    }

    #[tool(description = "List recent.")]
    pub async fn memory_recent(
        &self,
        Parameters(p): Parameters<RecentParams>,
    ) -> Result<CallToolResult, McpError> {
        let limit = p.limit.clamp(1, 50);
        let list = self
            .storage
            .recent_notes_for_user(&self.config.user_id, limit)
            .map_err(|e| McpError::internal_error(e, None))?;

        let json = serde_json::to_string(&list)
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;
        Ok(CallToolResult::success(vec![ContentBlock::text(json)]))
    }

    #[tool(description = "Archive note.")]
    pub async fn memory_forget(
        &self,
        Parameters(p): Parameters<ForgetParams>,
    ) -> Result<CallToolResult, McpError> {
        let (archived, deleted_ids) = self
            .storage
            .forget_note_for_user(&self.config.user_id, p.id)
            .map_err(|e| McpError::internal_error(e, None))?;
        if !archived {
            return Err(McpError::invalid_params(
                format!("Active note {} not found", p.id),
                None,
            ));
        }
        if let Some(ref qdrant) = self.qdrant
            && !deleted_ids.is_empty()
        {
            qdrant
                .delete_chunks(&deleted_ids)
                .await
                .map_err(|e| McpError::internal_error(e, None))?;
        }
        Ok(CallToolResult::success(vec![ContentBlock::text(format!(
            "{{\"archived\":true,\"id\":{}}}",
            p.id
        ))]))
    }
}

#[tool_handler]
impl ServerHandler for MemoryService {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_instructions("Arivu personal memory MCP server")
    }
}

pub struct QueryFeatures {
    pub top_cos: f32,
    pub top_bm25_norm: f32,
    pub top_rrf: f32,
    pub term_cov: f32,
    pub margin: f32,
}

pub fn compute_query_features(
    query: &str,
    candidates: &[crate::storage::SearchCandidate],
    ret_all: &[crate::models::RerankedItem],
) -> QueryFeatures {
    let top_cos = candidates
        .iter()
        .filter_map(|c| c.vec_distance.map(|d| (1.0 - (d * d) / 2.0) as f32))
        .fold(0.0f32, f32::max);
    let top_bm25_norm = candidates
        .iter()
        .filter_map(|c| {
            c.fts_rank.map(|r| {
                let b = (-r).max(0.0) as f32;
                b / (1.0 + b)
            })
        })
        .fold(0.0f32, f32::max);
    let top_rrf = ret_all.first().map(|r| r.score).unwrap_or(0.0);
    let second_rrf = ret_all.get(1).map(|r| r.score).unwrap_or(0.0);
    let margin = (top_rrf - second_rrf).max(0.0);

    let term_cov = if let Some(top_item) = ret_all.first()
        && let Some(c) = candidates.get(top_item.index)
    {
        let hay =
            format!("{} {} {} {}", c.title, c.section, c.summary, c.content).to_ascii_lowercase();
        let mut q_terms: Vec<String> = query
            .split(|ch: char| !ch.is_alphanumeric() && ch != '_')
            .filter(|s| s.chars().count() >= 2)
            .map(|s| s.to_ascii_lowercase())
            .collect();
        if q_terms.is_empty() {
            q_terms = query
                .split(|ch: char| !ch.is_alphanumeric() && ch != '_')
                .filter(|s| !s.is_empty())
                .map(|s| s.to_ascii_lowercase())
                .collect();
        }
        if q_terms.is_empty() {
            0.0
        } else {
            let matched = q_terms.iter().filter(|t| hay.contains(t.as_str())).count();
            matched as f32 / q_terms.len() as f32
        }
    } else {
        0.0
    };

    QueryFeatures {
        top_cos,
        top_bm25_norm,
        top_rrf,
        term_cov,
        margin,
    }
}

pub fn eval_cheap_gate(gate_type: &str, f: &QueryFeatures, cfg: &AppConfig) -> bool {
    match gate_type {
        "g4a" => f.top_cos >= cfg.gate_cos,
        "g4b" => f.term_cov >= cfg.gate_cov || f.top_bm25_norm >= cfg.gate_bm25,
        "g4c" => f.top_cos >= cfg.gate_cos && f.term_cov >= cfg.gate_cov,
        "g4c_or" => f.top_cos >= cfg.gate_cos || f.term_cov >= cfg.gate_cov,
        "g4d" => {
            let z = cfg.gate_w[0]
                + cfg.gate_w[1] * f.top_cos
                + cfg.gate_w[2] * f.term_cov
                + cfg.gate_w[3] * f.top_bm25_norm;
            let p = 1.0 / (1.0 + (-z).exp());
            p >= cfg.low_match_threshold
        }
        _ => true,
    }
}

pub fn score_without_rerank(
    candidates: &[crate::storage::SearchCandidate],
    mode: &str,
    limit: usize,
) -> Vec<crate::models::RerankedItem> {
    let mut fts_order: Vec<(usize, f64)> = candidates
        .iter()
        .enumerate()
        .filter_map(|(i, c)| c.fts_rank.map(|r| (i, r)))
        .collect();
    fts_order.sort_by(|a, b| a.1.total_cmp(&b.1));

    let mut vec_order: Vec<(usize, f64)> = candidates
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            if let Some(d) = c.vec_distance {
                Some((i, d))
            } else {
                c.qdrant_score.map(|s| (i, -(s as f64)))
            }
        })
        .collect();
    vec_order.sort_by(|a, b| a.1.total_cmp(&b.1));

    let mut scores = vec![0.0f32; candidates.len()];
    match mode {
        "keyword" => {
            for (rank, (idx, bm25)) in fts_order.iter().enumerate() {
                scores[*idx] = (-bm25 as f32).max(0.0) + 1.0 / (rank as f32 + 10.0);
            }
        }
        "vector" | "qdrant_hybrid" => {
            for (idx, neg_or_dist) in vec_order.iter() {
                if let Some(qs) = candidates[*idx].qdrant_score {
                    scores[*idx] = qs;
                } else {
                    scores[*idx] = 1.0 / (1.0 + *neg_or_dist as f32);
                }
            }
        }
        _ => {
            for (rank, (idx, _)) in fts_order.iter().enumerate() {
                scores[*idx] += 1.0 / (60.0 + rank as f32 + 1.0);
            }
            for (rank, (idx, _)) in vec_order.iter().enumerate() {
                scores[*idx] += 1.0 / (60.0 + rank as f32 + 1.0);
            }
        }
    }

    let mut indexed: Vec<(usize, f32)> = scores
        .into_iter()
        .enumerate()
        .filter(|(_, s)| *s > 0.0)
        .collect();
    indexed.sort_by(|a, b| b.1.total_cmp(&a.1));
    indexed
        .into_iter()
        .take(limit)
        .map(|(index, score)| crate::models::RerankedItem { index, score })
        .collect()
}

pub fn list_headings(markdown: &str) -> Vec<String> {
    markdown
        .lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            let hashes = trimmed.chars().take_while(|&c| c == '#').count();
            if hashes > 0 && hashes <= 6 {
                let rest = trimmed[hashes..].trim();
                if !rest.is_empty() && trimmed.as_bytes().get(hashes) == Some(&b' ') {
                    return Some(rest.to_string());
                }
            }
            None
        })
        .collect()
}

pub fn replace_section(
    existing_md: &str,
    section_name: &str,
    new_body: &str,
) -> Result<String, String> {
    let lines: Vec<&str> = existing_md.lines().collect();
    let target = section_name.trim().to_ascii_lowercase();
    let mut headings: Vec<(usize, usize, String)> = Vec::new(); // (line_idx, level, text)
    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        let hashes = trimmed.chars().take_while(|&c| c == '#').count();
        if hashes > 0 && hashes <= 6 && trimmed.as_bytes().get(hashes) == Some(&b' ') {
            let text = trimmed[hashes..].trim().to_string();
            if !text.is_empty() {
                headings.push((idx, hashes, text));
            }
        }
    }
    let all_names: Vec<String> = headings.iter().map(|(_, _, t)| t.clone()).collect();
    let matches: Vec<&(usize, usize, String)> = headings
        .iter()
        .filter(|(_, _, t)| t.to_ascii_lowercase() == target)
        .collect();
    if matches.is_empty() {
        return Err(format!(
            "Section '{}' not found. Available headings: {:?}",
            section_name, all_names
        ));
    }
    if matches.len() > 1 {
        return Err(format!(
            "Section '{}' is ambiguous ({} matches). Available headings: {:?}",
            section_name,
            matches.len(),
            all_names
        ));
    }
    let (start_idx, level, _) = *matches[0];
    let end_idx = headings
        .iter()
        .find(|(idx, lvl, _)| *idx > start_idx && *lvl <= level)
        .map(|(idx, _, _)| *idx)
        .unwrap_or(lines.len());

    let mut out: Vec<String> = Vec::new();
    for line in &lines[..start_idx] {
        out.push((*line).to_string());
    }
    let body_trimmed = new_body.trim();
    if body_trimmed.starts_with('#') {
        out.push(body_trimmed.to_string());
    } else {
        out.push(lines[start_idx].to_string());
        if !body_trimmed.is_empty() {
            out.push(body_trimmed.to_string());
        }
    }
    for line in &lines[end_idx..] {
        out.push((*line).to_string());
    }
    Ok(out.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_list_json_size_under_budget() {
        let tools = MemoryService::tool_router().list_all();
        let json = serde_json::to_string(&tools).expect("serialize tools/list");
        assert!(
            json.len() <= 2000,
            "tools/list JSON size is {} chars (must be <= 2000): {}",
            json.len(),
            json
        );
    }
}
