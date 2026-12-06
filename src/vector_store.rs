use crate::config::AppConfig;
use crate::models::build_sparse_vector;
use crate::storage::NewChunk;
use qdrant_client::Qdrant;
use qdrant_client::qdrant::{
    Condition, CreateCollectionBuilder, CreateFieldIndexCollectionBuilder, DeletePointsBuilder,
    Distance, FieldType, Filter, Fusion, NamedVectors, PointId, PointStruct, PointsIdsList,
    PrefetchQueryBuilder, Query, QueryPointsBuilder, SparseVectorConfig, SparseVectorParamsBuilder,
    UpsertPointsBuilder, VectorParamsBuilder, VectorsConfigBuilder,
};
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone)]
pub struct QdrantStore {
    client: Arc<Qdrant>,
    collection: String,
    pub hybrid: bool,
}

impl QdrantStore {
    pub async fn connect(config: &AppConfig) -> Result<Self, String> {
        let mut builder = Qdrant::from_url(&config.qdrant_url);
        if let Some(ref key) = config.qdrant_api_key {
            builder = builder.api_key(key.clone());
        }
        let client = builder
            .build()
            .map_err(|e| format!("qdrant client build: {e}"))?;

        let store = Self {
            client: Arc::new(client),
            collection: config.qdrant_collection.clone(),
            hybrid: config.qdrant_hybrid,
        };
        store.ensure_collection().await?;
        Ok(store)
    }

    async fn ensure_collection(&self) -> Result<(), String> {
        let exists = self
            .client
            .collection_exists(&self.collection)
            .await
            .map_err(|e| format!("qdrant collection_exists: {e}"))?;

        if !exists {
            let mut vectors = VectorsConfigBuilder::default();
            vectors
                .add_named_vector_params("dense", VectorParamsBuilder::new(384, Distance::Cosine));

            let mut sparse_map = HashMap::new();
            sparse_map.insert(
                "sparse".to_string(),
                SparseVectorParamsBuilder::default().build(),
            );

            self.client
                .create_collection(
                    CreateCollectionBuilder::new(&self.collection)
                        .vectors_config(vectors)
                        .sparse_vectors_config(SparseVectorConfig { map: sparse_map }),
                )
                .await
                .map_err(|e| format!("qdrant create_collection: {e}"))?;

            self.client
                .create_field_index(CreateFieldIndexCollectionBuilder::new(
                    &self.collection,
                    "user_id",
                    FieldType::Keyword,
                ))
                .await
                .map_err(|e| format!("qdrant create_field_index: {e}"))?;
        }
        Ok(())
    }

    pub async fn upsert_chunks(
        &self,
        user_id: &str,
        note_id: i64,
        chunks: &[(i64, NewChunk)],
    ) -> Result<(), String> {
        if chunks.is_empty() {
            return Ok(());
        }
        let mut points = Vec::with_capacity(chunks.len());
        for (chunk_id, ch) in chunks {
            let (sp_idx, sp_val) = build_sparse_vector(&ch.fts_content);
            let vectors = NamedVectors::default()
                .add_vector("dense", ch.embedding.clone())
                .add_vector(
                    "sparse",
                    qdrant_client::qdrant::SparseVector {
                        indices: sp_idx,
                        values: sp_val,
                    },
                );

            let payload = qdrant_client::Payload::try_from(json!({
                "user_id": user_id,
                "note_id": note_id,
                "chunk_id": *chunk_id,
            }))
            .map_err(|e| format!("qdrant payload: {e}"))?;

            points.push(PointStruct::new(*chunk_id as u64, vectors, payload));
        }

        self.client
            .upsert_points(UpsertPointsBuilder::new(&self.collection, points).wait(true))
            .await
            .map_err(|e| format!("qdrant upsert_points: {e}"))?;
        Ok(())
    }

    pub async fn delete_chunks(&self, chunk_ids: &[i64]) -> Result<(), String> {
        if chunk_ids.is_empty() {
            return Ok(());
        }
        let ids: Vec<PointId> = chunk_ids
            .iter()
            .map(|id| PointId::from(*id as u64))
            .collect();
        self.client
            .delete_points(
                DeletePointsBuilder::new(&self.collection)
                    .points(PointsIdsList { ids })
                    .wait(true),
            )
            .await
            .map_err(|e| format!("qdrant delete_points: {e}"))?;
        Ok(())
    }

    pub async fn search(
        &self,
        user_id: &str,
        query_vec: &[f32],
        query_text: &str,
        limit: usize,
        use_hybrid: bool,
    ) -> Result<Vec<(i64, f32)>, String> {
        let filter = Filter::must([Condition::matches("user_id", user_id.to_string())]);
        let req = if use_hybrid {
            let (sp_idx, sp_val) = build_sparse_vector(query_text);
            let dense_prefetch = PrefetchQueryBuilder::default()
                .query(Query::new_nearest(query_vec.to_vec()))
                .using("dense")
                .filter(filter.clone())
                .limit(limit as u64);
            let sparse_prefetch = PrefetchQueryBuilder::default()
                .query(Query::new_nearest(
                    qdrant_client::qdrant::VectorInput::new_sparse(sp_idx, sp_val),
                ))
                .using("sparse")
                .filter(filter)
                .limit(limit as u64);
            QueryPointsBuilder::new(&self.collection)
                .add_prefetch(dense_prefetch)
                .add_prefetch(sparse_prefetch)
                .query(Query::new_fusion(Fusion::Rrf))
                .limit(limit as u64)
                .build()
        } else {
            QueryPointsBuilder::new(&self.collection)
                .query(Query::new_nearest(query_vec.to_vec()))
                .using("dense")
                .filter(filter)
                .limit(limit as u64)
                .build()
        };

        let resp = self
            .client
            .query(req)
            .await
            .map_err(|e| format!("qdrant query: {e}"))?;

        let mut out = Vec::with_capacity(resp.result.len());
        for pt in resp.result {
            if let Some(qdrant_client::qdrant::point_id::PointIdOptions::Num(num)) =
                pt.id.and_then(|p| p.point_id_options)
            {
                out.push((num as i64, pt.score));
            }
        }
        Ok(out)
    }
}
