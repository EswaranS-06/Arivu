use second_brain::{
    models::ModelEngine,
    storage::{NewChunk, Storage},
    tools::{compute_query_features, score_without_rerank},
};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

#[derive(Serialize)]
struct QueryRow {
    split: String,
    id: String,
    qtype: String,
    is_no_answer: bool,
    top1_any: bool,
    top3_any: bool,
    low_right_id: bool,
    top_cos: f32,
    top_bm25_norm: f32,
    top_rrf: f32,
    term_cov: f32,
    margin: f32,
}

#[tokio::main]
async fn main() {
    let tmp_root = std::env::var("TMP_ROOT").unwrap_or_else(|_| "/tmp/arivu_eval".to_string());
    let notes_json =
        std::fs::read_to_string(format!("{tmp_root}/notes_B.json")).expect("notes_B.json");
    let notes: Vec<serde_json::Value> = serde_json::from_str(&notes_json).unwrap();
    let qs_json = std::fs::read_to_string(format!("{tmp_root}/all_questions.json"))
        .expect("all_questions.json");
    let qs: Vec<serde_json::Value> = serde_json::from_str(&qs_json).unwrap();

    let db_dir_str = format!("{tmp_root}/d1_feat_db");
    let db_dir = Path::new(&db_dir_str);
    let _ = std::fs::remove_dir_all(db_dir);
    std::fs::create_dir_all(db_dir).unwrap();
    let storage = Arc::new(Storage::open_with_dim(&db_dir.join("memory.db"), 384).unwrap());
    let models_dir =
        std::env::var("MODELS_CACHE_DIR").unwrap_or_else(|_| "./data/models".to_string());
    let models = ModelEngine::load_with_model(Path::new(&models_dir), "bge-small").unwrap();

    let mut title_to_id: HashMap<String, i64> = HashMap::new();
    for n in &notes {
        let title = n["title"].as_str().unwrap();
        let ntype = n["type"].as_str().unwrap();
        let tags: Vec<String> = n["tags"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect();
        let md = n["markdown"].as_str().unwrap();
        let embedded = models
            .chunk_and_embed_opts(title.to_string(), md.to_string(), 400, true)
            .await
            .unwrap();
        let chunks: Vec<NewChunk> = embedded
            .into_iter()
            .map(|(p, v)| NewChunk {
                section: p.section,
                content: p.content.clone(),
                summary: p.summary,
                fts_content: format!("{}\n{}", p.context_line, p.content),
                token_count: p.token_count,
                embedding: v,
            })
            .collect();
        let res = storage
            .save_note_with_meta(
                "default",
                None,
                title,
                ntype,
                &tags,
                md,
                &chunks,
                true,
                "canonical",
                "eval",
                None,
                None,
                None,
                None,
            )
            .unwrap();
        title_to_id.insert(title.to_lowercase(), res.id);
    }

    let mut out = Vec::new();
    for q in &qs {
        let split = q["split"].as_str().unwrap().to_string();
        let id = q["id"].as_str().unwrap().to_string();
        let qtype = q["type"].as_str().unwrap().to_string();
        let query = q["question"].as_str().unwrap();
        let exp_raw = q["expected_note_title"].as_str().unwrap();
        let exp_ids: HashSet<i64> = exp_raw
            .split(';')
            .map(|s| s.trim().to_lowercase())
            .filter_map(|t| title_to_id.get(&t).copied())
            .collect();

        let qvec = models.embed_query(query).await.unwrap();
        let cands = storage
            .search_candidates_for_user("default", query, Some(&qvec), None, 20, true)
            .unwrap();
        let ret_all = score_without_rerank(&cands, "hybrid", cands.len());
        let f = compute_query_features(query, &cands, &ret_all);

        let mut seen = HashSet::new();
        let mut top3_ids = Vec::new();
        for r in &ret_all {
            if let Some(c) = cands.get(r.index)
                && seen.insert(c.note_id)
            {
                top3_ids.push(c.note_id);
                if top3_ids.len() >= 3 {
                    break;
                }
            }
        }
        let top1_any = top3_ids.first().is_some_and(|nid| exp_ids.contains(nid));
        let top3_any = top3_ids.iter().any(|nid| exp_ids.contains(nid));
        let low_right_id = top3_ids.iter().take(2).any(|nid| exp_ids.contains(nid));

        out.push(QueryRow {
            split,
            id,
            qtype: qtype.clone(),
            is_no_answer: qtype == "no-answer",
            top1_any,
            top3_any,
            low_right_id,
            top_cos: f.top_cos,
            top_bm25_norm: f.top_bm25_norm,
            top_rrf: f.top_rrf,
            term_cov: f.term_cov,
            margin: f.margin,
        });
    }

    std::fs::write(
        format!("{tmp_root}/d1_features.json"),
        serde_json::to_string_pretty(&out).unwrap(),
    )
    .unwrap();
    let _ = std::fs::remove_dir_all(db_dir);
    println!("Wrote {} query feature rows.", out.len());
}
