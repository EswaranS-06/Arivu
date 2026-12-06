use fastembed::{
    EmbeddingModel, RerankInitOptions, RerankerModel, TextEmbedding, TextInitOptions, TextRerank,
};
use std::path::Path;
use std::sync::{Arc, Mutex};
use tokio::sync::Semaphore;

pub const BGE_QUERY_PREFIX: &str = "Represent this sentence for searching relevant passages: ";
pub const TARGET_CHUNK_TOKENS: usize = 400;
pub const MAX_CHUNK_TOKENS: usize = 480; // BGE-small-en-v1.5 max is 512 incl. [CLS]/[SEP]

#[derive(Clone, Debug)]
pub struct ChunkPiece {
    pub section: String,
    pub content: String,
    pub summary: String,
    pub context_line: String,
    pub token_count: usize,
}

#[derive(Clone, Debug)]
pub struct RerankedItem {
    pub index: usize,
    pub score: f32,
}

pub struct ModelEngine {
    embedder: Mutex<TextEmbedding>,
    reranker: Mutex<TextRerank>,
    gate: Semaphore,
    pub model_name: String,
    pub vector_dim: usize,
    pub use_bge_prefix: bool,
    pub use_gemma_prompt: bool,
}

pub fn resolve_embedding_spec(
    name: &str,
) -> Result<(String, EmbeddingModel, usize, bool, bool), String> {
    match name.trim().to_ascii_lowercase().as_str() {
        "bge-small" | "bge-small-en-v1.5" | "" => Ok((
            "bge-small".to_string(),
            EmbeddingModel::BGESmallENV15,
            384,
            true,
            false,
        )),
        "bge-base" | "bge-base-en-v1.5" => Ok((
            "bge-base".to_string(),
            EmbeddingModel::BGEBaseENV15,
            768,
            true,
            false,
        )),
        "bge-m3" => Ok((
            "bge-m3".to_string(),
            EmbeddingModel::BGEM3,
            1024,
            false,
            false,
        )),
        "embeddinggemma" | "embeddinggemma-300m" => Ok((
            "embeddinggemma".to_string(),
            EmbeddingModel::EmbeddingGemma300M,
            768,
            false,
            true,
        )),
        other => Err(format!(
            "Unsupported EMBED_MODEL '{other}'. Supported: bge-small, bge-base, bge-m3, embeddinggemma"
        )),
    }
}

impl ModelEngine {
    pub fn load(cache_dir: &Path) -> Result<Arc<Self>, String> {
        Self::load_with_model(cache_dir, "bge-small")
    }

    pub fn load_with_model(cache_dir: &Path, embed_model_name: &str) -> Result<Arc<Self>, String> {
        let (canonical_name, emb_model, vector_dim, use_bge_prefix, use_gemma_prompt) =
            resolve_embedding_spec(embed_model_name)?;
        std::fs::create_dir_all(cache_dir).map_err(|e| format!("create model cache dir: {e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(cache_dir, std::fs::Permissions::from_mode(0o700));
        }

        let embedder = TextEmbedding::try_new(
            TextInitOptions::new(emb_model)
                .with_cache_dir(cache_dir.to_path_buf())
                .with_show_download_progress(false),
        )
        .map_err(|e| format!("load embedding model: {e}"))?;

        let reranker = TextRerank::try_new(
            RerankInitOptions::new(RerankerModel::JINARerankerV1TurboEn)
                .with_cache_dir(cache_dir.to_path_buf())
                .with_show_download_progress(false),
        )
        .map_err(|e| format!("load reranker model: {e}"))?;

        Ok(Arc::new(Self {
            embedder: Mutex::new(embedder),
            reranker: Mutex::new(reranker),
            gate: Semaphore::new(2),
            model_name: canonical_name,
            vector_dim,
            use_bge_prefix,
            use_gemma_prompt,
        }))
    }

    pub fn count_tokens(&self, text: &str) -> Result<usize, String> {
        let guard = self
            .embedder
            .lock()
            .map_err(|_| "embedder lock poisoned".to_string())?;
        if text.len() <= 1500 {
            let enc = guard
                .tokenizer
                .encode(text, false)
                .map_err(|e| format!("tokenize error: {e}"))?;
            return Ok(enc.len());
        }
        let mut total = 0usize;
        let mut start = 0usize;
        while start < text.len() {
            let mut end = (start + 1200).min(text.len());
            while end < text.len() && !text.is_char_boundary(end) {
                end += 1;
            }
            let enc = guard
                .tokenizer
                .encode(&text[start..end], false)
                .map_err(|e| format!("tokenize error: {e}"))?;
            total += enc.len();
            start = end;
        }
        Ok(total)
    }

    pub fn chunk_markdown(&self, title: &str, markdown: &str) -> Result<Vec<ChunkPiece>, String> {
        self.chunk_markdown_with_target(title, markdown, TARGET_CHUNK_TOKENS)
    }

    pub fn chunk_markdown_with_target(
        &self,
        title: &str,
        markdown: &str,
        target_tokens: usize,
    ) -> Result<Vec<ChunkPiece>, String> {
        let max_tokens = (target_tokens + 80).min(620);
        let sections = split_by_headings(title, markdown);
        let mut chunks = Vec::new();

        for (sec_name, sec_body) in sections {
            let trimmed = sec_body.trim();
            if trimmed.is_empty() {
                continue;
            }
            let tok_len = self.count_tokens(trimmed)?;
            if tok_len <= max_tokens {
                let summary = one_line_summary(trimmed, &sec_name, 120);
                let context_line = format!("{title} > {sec_name} | {summary}");
                chunks.push(ChunkPiece {
                    section: sec_name,
                    content: trimmed.to_string(),
                    summary,
                    context_line,
                    token_count: tok_len,
                });
                continue;
            }

            // Split oversized section by paragraphs, then lines, then words,
            // packing up to TARGET_CHUNK_TOKENS and never exceeding MAX_CHUNK_TOKENS.
            let mut buf = String::new();
            for para in split_units(trimmed) {
                let candidate = if buf.is_empty() {
                    para.clone()
                } else {
                    format!("{buf}\n\n{para}")
                };
                let cand_tokens = self.count_tokens(&candidate)?;
                if cand_tokens <= target_tokens {
                    buf = candidate;
                } else if !buf.is_empty() {
                    let buf_tokens = self.count_tokens(&buf)?;
                    let summary = one_line_summary(&buf, &sec_name, 120);
                    let context_line = format!("{title} > {sec_name} | {summary}");
                    chunks.push(ChunkPiece {
                        section: sec_name.clone(),
                        content: buf,
                        summary,
                        context_line,
                        token_count: buf_tokens,
                    });
                    if self.count_tokens(&para)? <= max_tokens {
                        buf = para;
                    } else {
                        self.push_word_split_with(
                            title,
                            &sec_name,
                            &para,
                            &mut chunks,
                            target_tokens,
                            max_tokens,
                        )?;
                        buf = String::new();
                    }
                } else {
                    self.push_word_split_with(
                        title,
                        &sec_name,
                        &para,
                        &mut chunks,
                        target_tokens,
                        max_tokens,
                    )?;
                }
            }
            if !buf.is_empty() {
                let buf_tokens = self.count_tokens(&buf)?;
                let summary = one_line_summary(&buf, &sec_name, 120);
                let context_line = format!("{title} > {sec_name} | {summary}");
                chunks.push(ChunkPiece {
                    section: sec_name,
                    content: buf,
                    summary,
                    context_line,
                    token_count: buf_tokens,
                });
            }
        }

        if chunks.is_empty() {
            let fallback = title.trim();
            let tc = self.count_tokens(fallback)?;
            let summary = fallback.to_string();
            let context_line = format!("{title} > {fallback} | {summary}");
            chunks.push(ChunkPiece {
                section: fallback.to_string(),
                content: fallback.to_string(),
                summary,
                context_line,
                token_count: tc,
            });
        }
        Ok(chunks)
    }

    fn push_word_split_with(
        &self,
        title: &str,
        section: &str,
        text: &str,
        out: &mut Vec<ChunkPiece>,
        target_tokens: usize,
        max_tokens: usize,
    ) -> Result<(), String> {
        let mut buf = String::new();
        for word in text.split_whitespace() {
            let cand = if buf.is_empty() {
                word.to_string()
            } else {
                format!("{buf} {word}")
            };
            let tc = self.count_tokens(&cand)?;
            if tc <= target_tokens {
                buf = cand;
            } else if !buf.is_empty() {
                let buf_tc = self.count_tokens(&buf)?;
                let summary = one_line_summary(&buf, section, 120);
                let context_line = format!("{title} > {section} | {summary}");
                out.push(ChunkPiece {
                    section: section.to_string(),
                    content: buf,
                    summary,
                    context_line,
                    token_count: buf_tc,
                });
                buf = truncate_to_max_tokens(self, word, max_tokens)?;
            } else {
                let piece = truncate_to_max_tokens(self, word, max_tokens)?;
                let ptc = self.count_tokens(&piece)?;
                let summary = one_line_summary(&piece, section, 120);
                let context_line = format!("{title} > {section} | {summary}");
                out.push(ChunkPiece {
                    section: section.to_string(),
                    content: piece,
                    summary,
                    context_line,
                    token_count: ptc,
                });
            }
        }
        if !buf.is_empty() {
            let buf_tc = self.count_tokens(&buf)?;
            let summary = one_line_summary(&buf, section, 120);
            let context_line = format!("{title} > {section} | {summary}");
            out.push(ChunkPiece {
                section: section.to_string(),
                content: buf,
                summary,
                context_line,
                token_count: buf_tc,
            });
        }
        Ok(())
    }

    pub async fn chunk_and_embed(
        self: &Arc<Self>,
        title: String,
        markdown: String,
    ) -> Result<Vec<(ChunkPiece, Vec<f32>)>, String> {
        self.chunk_and_embed_with_target(title, markdown, TARGET_CHUNK_TOKENS)
            .await
    }

    pub async fn chunk_and_embed_with_target(
        self: &Arc<Self>,
        title: String,
        markdown: String,
        target_tokens: usize,
    ) -> Result<Vec<(ChunkPiece, Vec<f32>)>, String> {
        self.chunk_and_embed_opts(title, markdown, target_tokens, true)
            .await
    }

    pub async fn chunk_and_embed_opts(
        self: &Arc<Self>,
        title: String,
        markdown: String,
        target_tokens: usize,
        include_context: bool,
    ) -> Result<Vec<(ChunkPiece, Vec<f32>)>, String> {
        self.chunk_and_embed_batched(title, markdown, target_tokens, include_context, 8, false)
            .await
    }

    pub async fn chunk_and_embed_batched(
        self: &Arc<Self>,
        title: String,
        markdown: String,
        target_tokens: usize,
        include_context: bool,
        batch_size: usize,
        sort_by_len: bool,
    ) -> Result<Vec<(ChunkPiece, Vec<f32>)>, String> {
        let _permit = self
            .gate
            .acquire()
            .await
            .map_err(|_| "semaphore closed".to_string())?;
        let engine = Arc::clone(self);
        tokio::task::spawn_blocking(move || {
            let chunks = engine.chunk_markdown_with_target(&title, &markdown, target_tokens)?;
            let texts: Vec<String> = chunks
                .iter()
                .map(|c| {
                    let body = if include_context {
                        format!("{}\n{}", c.context_line, c.content)
                    } else {
                        c.content.clone()
                    };
                    if engine.use_gemma_prompt {
                        let t = if title.trim().is_empty() {
                            "none"
                        } else {
                            title.trim()
                        };
                        format!("title: {t} | text: {body}")
                    } else {
                        body
                    }
                })
                .collect();
            let bs = batch_size.max(1);
            let mut guard = engine
                .embedder
                .lock()
                .map_err(|_| "embedder lock poisoned".to_string())?;
            let vecs = if sort_by_len && texts.len() > 1 {
                let mut order: Vec<usize> = (0..texts.len()).collect();
                order.sort_by_key(|&i| texts[i].len());
                let sorted_texts: Vec<String> = order.iter().map(|&i| texts[i].clone()).collect();
                let sorted_vecs = guard
                    .embed(sorted_texts, Some(bs))
                    .map_err(|e| format!("embed chunks: {e}"))?;
                let mut out = vec![Vec::new(); texts.len()];
                for (orig_idx, v) in order.into_iter().zip(sorted_vecs) {
                    out[orig_idx] = v;
                }
                out
            } else {
                guard
                    .embed(texts, Some(bs))
                    .map_err(|e| format!("embed chunks: {e}"))?
            };
            Ok(chunks.into_iter().zip(vecs).collect())
        })
        .await
        .map_err(|e| format!("blocking join: {e}"))?
    }

    pub async fn embed_query(self: &Arc<Self>, query: &str) -> Result<Vec<f32>, String> {
        let _permit = self
            .gate
            .acquire()
            .await
            .map_err(|_| "semaphore closed".to_string())?;
        let engine = Arc::clone(self);
        let prefixed = if self.use_bge_prefix {
            format!("{BGE_QUERY_PREFIX}{query}")
        } else if self.use_gemma_prompt {
            format!("task: search result | query: {query}")
        } else {
            query.to_string()
        };
        tokio::task::spawn_blocking(move || {
            let mut guard = engine
                .embedder
                .lock()
                .map_err(|_| "embedder lock poisoned".to_string())?;
            let mut vecs = guard
                .embed(vec![prefixed], None)
                .map_err(|e| format!("embed query: {e}"))?;
            vecs.pop()
                .ok_or_else(|| "empty embedding output".to_string())
        })
        .await
        .map_err(|e| format!("blocking join: {e}"))?
    }

    pub async fn rerank(
        self: &Arc<Self>,
        query: String,
        docs: Vec<String>,
        top_n: usize,
    ) -> Result<Vec<RerankedItem>, String> {
        if docs.is_empty() {
            return Ok(Vec::new());
        }
        let _permit = self
            .gate
            .acquire()
            .await
            .map_err(|_| "semaphore closed".to_string())?;
        let engine = Arc::clone(self);
        tokio::task::spawn_blocking(move || {
            let mut guard = engine
                .reranker
                .lock()
                .map_err(|_| "reranker lock poisoned".to_string())?;
            let results = guard
                .rerank(query, docs, false, None)
                .map_err(|e| format!("rerank: {e}"))?;
            Ok(results
                .into_iter()
                .take(top_n)
                .map(|r| RerankedItem {
                    index: r.index,
                    score: r.score,
                })
                .collect())
        })
        .await
        .map_err(|e| format!("blocking join: {e}"))?
    }

    pub fn truncate_to_token_cap(
        &self,
        text: &str,
        max_tok: usize,
    ) -> Result<(String, bool), String> {
        if self.count_tokens(text)? <= max_tok {
            return Ok((text.to_string(), false));
        }
        let mut lo = 0usize;
        let mut hi = text.len();
        while lo < hi {
            let mid = text.floor_char_boundary((lo + hi + 1) / 2);
            if mid == lo {
                break;
            }
            if self.count_tokens(&text[..mid])? <= max_tok {
                lo = mid;
            } else {
                hi = text.floor_char_boundary(mid.saturating_sub(1));
            }
        }
        let mut out = text[..lo].trim_end().to_string();
        out.push_str("\n...[truncated]");
        Ok((out, true))
    }
}

pub fn one_line_summary(content: &str, section: &str, max_chars: usize) -> String {
    let mut picked = "";
    for line in content.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') || t.starts_with("```") {
            continue;
        }
        picked = t;
        break;
    }
    if picked.is_empty() {
        picked = section.trim();
    }
    let cleaned: String = picked
        .trim_start_matches(|c: char| c == '-' || c == '*' || c == '>' || c == ' ')
        .replace(['*', '`'], "");
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut iter = collapsed.chars();
    let short: String = iter.by_ref().take(max_chars).collect();
    if iter.next().is_some() {
        format!("{short}...")
    } else {
        short
    }
}

pub fn build_sparse_vector(text: &str) -> (Vec<u32>, Vec<f32>) {
    use std::collections::BTreeMap;
    let mut counts: BTreeMap<u32, u32> = BTreeMap::new();
    for tok in text
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|s| !s.is_empty())
    {
        let mut h: u32 = 2166136261;
        for b in tok.to_ascii_lowercase().as_bytes() {
            h ^= *b as u32;
            h = h.wrapping_mul(16777619);
        }
        let idx = h % 1_000_000;
        *counts.entry(idx).or_insert(0) += 1;
    }
    let mut indices = Vec::with_capacity(counts.len());
    let mut values = Vec::with_capacity(counts.len());
    for (idx, tf) in counts {
        indices.push(idx);
        values.push(1.0 + (tf as f32).ln());
    }
    (indices, values)
}

fn split_by_headings(title: &str, markdown: &str) -> Vec<(String, String)> {
    let mut sections = Vec::new();
    let mut cur_sec = title.trim().to_string();
    let mut cur_lines: Vec<String> = Vec::new();

    for line in markdown.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with('#') && trimmed.chars().take_while(|&c| c == '#').count() <= 6 {
            let heading = trimmed.trim_start_matches('#').trim();
            if !heading.is_empty() {
                if !cur_lines.is_empty() {
                    sections.push((cur_sec, cur_lines.join("\n")));
                    cur_lines = Vec::new();
                }
                cur_sec = heading.to_string();
            }
        }
        cur_lines.push(line.to_string());
    }
    if !cur_lines.is_empty() {
        sections.push((cur_sec, cur_lines.join("\n")));
    }
    sections
}

fn split_units(text: &str) -> Vec<String> {
    text.split("\n\n")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn truncate_to_max_tokens(
    engine: &ModelEngine,
    text: &str,
    max_tok: usize,
) -> Result<String, String> {
    if engine.count_tokens(text)? <= max_tok {
        return Ok(text.to_string());
    }
    let mut end = text.len();
    while end > 0 {
        end = text.floor_char_boundary(end / 2);
        let slice = &text[..end];
        if engine.count_tokens(slice)? <= max_tok {
            return Ok(slice.to_string());
        }
    }
    Ok(String::new())
}
