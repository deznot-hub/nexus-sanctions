// Copyright 2026 deznot.com
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

use std::collections::HashMap;
use std::sync::Arc;
use sqlx::PgPool;
use tokio::sync::RwLock;
use tracing::info;

use super::embeddings::SharedEmbeddingClient;
use super::jaro_winkler::jw_similarity;
use super::prepared::PreparedFields;
use super::scorer::{score_entity, SearchResult};
use super::tfidf::TfIdfIndex;

/// Indexed entity — in-memory representation for fast search.
#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct IndexedEntity {
    pub id: String,
    pub source: String,
    pub source_id: String,
    pub entity_type: String,
    pub name: String,
    pub alt_names: Vec<String>,
    pub historical_names: Vec<(String, String)>, // (value, info_type)
    pub addresses: Vec<(Option<String>, Option<String>, Option<String>, Option<String>)>,
    pub government_ids: Vec<(String, Option<String>, String)>,
    pub program: Option<String>,
    pub reference_number: Option<String>,
    pub prepared: PreparedFields,
}

/// In-memory search engine for sanctions screening.
#[allow(dead_code)]
pub struct SearchEngine {
    entities: Vec<IndexedEntity>,
    /// Token → entity indices (inverted index for name terms)
    name_index: HashMap<String, Vec<usize>>,
    /// Normalized ID key → entity index
    id_index: HashMap<String, usize>,
    /// TF-IDF index (optional)
    tfidf: TfIdfIndex,
    /// Embedding client for cross-script matching (optional)
    embedding_client: Option<SharedEmbeddingClient>,
    /// Version string (timestamp of last build)
    version: String,
}

impl SearchEngine {
    /// Create an empty search engine (used for lazy background initialization).
    pub fn empty() -> Self {
        Self {
            entities: vec![],
            name_index: HashMap::new(),
            id_index: HashMap::new(),
            tfidf: TfIdfIndex::new(),
            embedding_client: None,
            version: "empty".into(),
        }
    }

    /// Build search engine from PostgreSQL database.
    pub async fn build_from_db(pool: &PgPool) -> anyhow::Result<Self> {
        info!("[search-engine] building in-memory index from database...");

        // Fetch all active entities
        let entities_db: Vec<(
            uuid::Uuid, String, String, String, String,
            Option<String>, Option<String>, Option<String>, Option<String>, Option<String>,
        )> = sqlx::query_as(
            r#"SELECT e.id, e.source, e.external_id, e.entity_type, e.primary_name,
                      e.first_name, e.last_name, e.title, e.designation, e.reference_number
               FROM sanctions.san_entities e
               WHERE e.is_active = true
               ORDER BY e.source, e.external_id"#,
        )
        .fetch_all(pool)
        .await?;

        info!("[search-engine] fetched {} active entities", entities_db.len());

        let mut entities = Vec::with_capacity(entities_db.len());
        let mut name_index: HashMap<String, Vec<usize>> = HashMap::new();
        let mut id_index: HashMap<String, usize> = HashMap::new();
        let mut tfidf = TfIdfIndex::new();

        for (idx, row) in entities_db.iter().enumerate() {
            let (id, source, source_id, entity_type, primary_name, _first, _last, _title, _designation, ref_num) = row;

            // Fetch aliases for this entity
            let aliases: Vec<(String, Option<String>)> = sqlx::query_as(
                "SELECT alias_name, alias_type FROM sanctions.san_aliases WHERE entity_id = $1",
            )
            .bind(id)
            .fetch_all(pool)
            .await
            .unwrap_or_default();

            let alt_names: Vec<String> = aliases.iter().map(|(name, _)| name.clone()).collect();

            // Fetch documents (government IDs)
            let docs: Vec<(Option<String>, Option<String>, String)> = sqlx::query_as(
                r#"SELECT doc_type, country, COALESCE(doc_number, '')
                   FROM sanctions.san_documents WHERE entity_id = $1"#,
            )
            .bind(id)
            .fetch_all(pool)
            .await
            .unwrap_or_default();

            let government_ids: Vec<(String, Option<String>, String)> = docs
                .into_iter()
                .filter_map(|(t, c, n)| {
                    if n.is_empty() { None }
                    else { Some((t.unwrap_or_default(), c, n)) }
                })
                .collect();

            // Fetch addresses
            let addresses: Vec<(Option<String>, Option<String>, Option<String>, Option<String>)> = sqlx::query_as(
                r#"SELECT country, city, address_line, zip_code
                   FROM sanctions.san_addresses WHERE entity_id = $1"#,
            )
            .bind(id)
            .fetch_all(pool)
            .await
            .unwrap_or_default();

            // Fetch program
            let program: Option<String> = sqlx::query_as::<_, (Option<String>,)>(
                "SELECT program FROM sanctions.san_entities WHERE id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .ok()
            .flatten()
            .and_then(|(p,)| p);

            // Build prepared fields
            let historical_names: Vec<(String, String)> = vec![]; // TODO: from san_historical_info
            let prepared = PreparedFields::build(
                primary_name,
                &alt_names,
                &historical_names,
                &addresses,
                &government_ids,
            );

            // Add to TF-IDF index
            tfidf.add_document(&prepared.name_fields);

            // Build inverted index for name tokens
            for term in &prepared.name_fields {
                name_index.entry(term.clone()).or_default().push(idx);
            }
            for alt_fields in &prepared.alt_name_fields {
                for term in alt_fields {
                    name_index.entry(term.clone()).or_default().push(idx);
                }
            }

            // Build ID index
            for id_field in &prepared.id_fields {
                id_index.insert(id_field.normalized_key.clone(), idx);
            }

            entities.push(IndexedEntity {
                id: id.to_string(),
                source: source.clone(),
                source_id: source_id.clone(),
                entity_type: entity_type.clone(),
                name: primary_name.clone(),
                alt_names: alt_names.clone(),
                historical_names,
                addresses,
                government_ids,
                program,
                reference_number: ref_num.clone(),
                prepared,
            });
        }

        tfidf.finalize();
        let count = entities.len();

        info!(
            "[search-engine] index built: {} entities, {} name tokens, {} IDs, tfidf={}",
            count, name_index.len(), id_index.len(), tfidf.enabled()
        );

        Ok(SearchEngine {
            entities,
            name_index,
            id_index,
            tfidf,
            embedding_client: None,
            version: chrono::Utc::now().to_rfc3339(),
        })
    }

    /// Search for matches against the index.
    #[allow(dead_code)]
    pub fn search(
        &self,
        query: &str,
        _query_type: &str,
        threshold: f64,
        max_results: usize,
    ) -> Vec<SearchResult> {
        let normalized = crate::normalizer::normalize_name(query);
        if normalized.is_empty() {
            return vec![];
        }

        let query_terms: Vec<String> = normalized.split_whitespace().map(|s| s.to_string()).collect();
        if query_terms.is_empty() {
            return vec![];
        }

        let _threshold_norm = threshold / 100.0;

        // Find candidate entities via inverted index (entities sharing at least one token)
        let mut candidate_indices: Vec<usize> = Vec::new();
        let mut seen = std::collections::HashSet::new();

        for term in &query_terms {
            if let Some(indices) = self.name_index.get(term) {
                for &idx in indices {
                    if seen.insert(idx) {
                        candidate_indices.push(idx);
                    }
                }
            }
        }

        // Also check ID index if query looks like an ID
        // (TODO: parse query for ID patterns)

        // If no candidates from inverted index, try a broader scan
        // using first query term with fuzzy matching against all name tokens
        if candidate_indices.is_empty() {
            // Fallback: scan all entities (slow, but ensures we don't miss matches)
            // Only do this if the dataset is small enough
            if self.entities.len() <= 50_000 {
                candidate_indices = (0..self.entities.len()).collect();
            } else {
                // For large datasets, try prefix matching on first term
                let first_term = &query_terms[0];
                for (token, indices) in &self.name_index {
                    if jw_similarity(first_term, token) > 0.7 {
                        for &idx in indices {
                            if seen.insert(idx) {
                                candidate_indices.push(idx);
                            }
                        }
                    }
                }
            }
        }

        // Score each candidate
        let mut results: Vec<SearchResult> = Vec::new();
        for idx in candidate_indices {
            let entity = &self.entities[idx];
            if let Some(result) = score_entity(
                &normalized,
                &query_terms,
                None,       // query_address — TODO
                None,       // query_id — TODO
                None,       // query_embedding — TODO (async search)
                &entity.name,
                &entity.prepared,
                entity.program.as_deref(),
                entity.reference_number.as_deref(),
                &entity.source,
                &entity.id,
                &entity.entity_type,
                &entity.alt_names,
                if self.tfidf.enabled() { Some(&self.tfidf) } else { None },
            ) {
                if result.match_score >= threshold {
                    results.push(result);
                }
            }
        }

        // Sort by score descending
        results.sort_by(|a, b| {
            b.match_score.partial_cmp(&a.match_score).unwrap_or(std::cmp::Ordering::Equal)
        });

        results.truncate(max_results);
        results
    }

    /// Get the number of indexed entities.
    pub fn len(&self) -> usize {
        self.entities.len()
    }

    /// Get the index version string.
    pub fn version(&self) -> &str {
        &self.version
    }

    /// Attach an embedding client and precompute embeddings for all entities.
    /// This is called after build_from_db if embeddings are enabled.
    pub async fn with_embedding_client(mut self, client: SharedEmbeddingClient) -> Self {
        if client.is_enabled() {
            info!("[search-engine] precomputing embeddings for {} entities...", self.entities.len());
            for entity in &mut self.entities {
                if entity.prepared.script != "latin" && entity.prepared.script != "unknown" {
                    match client.embed(&entity.prepared.name).await {
                        Ok(emb) if !emb.is_empty() => {
                            entity.prepared.name_embedding = Some(emb);
                        }
                        Ok(_) => {}
                        Err(e) => {
                            tracing::warn!("[embeddings] failed for '{}': {}", entity.prepared.name, e);
                        }
                    }
                }
            }
            let embedded = self.entities.iter()
                .filter(|e| e.prepared.name_embedding.is_some())
                .count();
            info!("[search-engine] embeddings computed for {} entities", embedded);
        }
        self.embedding_client = Some(client);
        self
    }

    /// Async search with embedding support for cross-script matching.
    /// Computes query embedding on-the-fly if embeddings are enabled and scripts differ.
    pub async fn search_async(
        &self,
        query: &str,
        _query_type: &str,
        query_address: Option<&str>,
        threshold: f64,
        max_results: usize,
    ) -> Vec<SearchResult> {
        let normalized = crate::normalizer::normalize_name(query);
        if normalized.is_empty() {
            return vec![];
        }

        let query_terms: Vec<String> = normalized.split_whitespace().map(|s| s.to_string()).collect();
        if query_terms.is_empty() {
            return vec![];
        }

        // Compute query embedding if client is available
        let query_embedding: Option<super::embeddings::Embedding> = if let Some(ref client) = self.embedding_client {
            if client.is_enabled() {
                client.embed(&normalized).await.ok().filter(|e| !e.is_empty())
            } else {
                None
            }
        } else {
            None
        };

        // Find candidate entities via inverted index
        let mut candidate_indices: Vec<usize> = Vec::new();
        let mut seen = std::collections::HashSet::new();

        for term in &query_terms {
            if let Some(indices) = self.name_index.get(term) {
                for &idx in indices {
                    if seen.insert(idx) {
                        candidate_indices.push(idx);
                    }
                }
            }
        }

        // Fallback: scan all if no candidates and dataset is small
        if candidate_indices.is_empty() && self.entities.len() <= 50_000 {
            candidate_indices = (0..self.entities.len()).collect();
        }

        let mut results: Vec<SearchResult> = Vec::new();
        for idx in candidate_indices {
            let entity = &self.entities[idx];
            if let Some(result) = score_entity(
                &normalized,
                &query_terms,
                query_address,
                None,
                query_embedding.as_ref(),
                &entity.name,
                &entity.prepared,
                entity.program.as_deref(),
                entity.reference_number.as_deref(),
                &entity.source,
                &entity.id,
                &entity.entity_type,
                &entity.alt_names,
                if self.tfidf.enabled() { Some(&self.tfidf) } else { None },
            ) {
                if result.match_score >= threshold {
                    results.push(result);
                }
            }
        }

        results.sort_by(|a, b| {
            b.match_score.partial_cmp(&a.match_score).unwrap_or(std::cmp::Ordering::Equal)
        });
        results.truncate(max_results);
        results
    }
}

/// Shared search engine handle — Arc<RwLock<SearchEngine>>.
pub type SharedSearchEngine = Arc<RwLock<SearchEngine>>;

/// Build and return a shared search engine.
/// If embeddings are enabled in config, precomputes embeddings for non-Latin entities.
pub async fn build_shared(pool: &PgPool) -> anyhow::Result<SharedSearchEngine> {
    let engine = SearchEngine::build_from_db(pool).await?;

    // Check if embeddings are enabled
    let emb_config = super::embeddings::EmbeddingConfig::from_env();
    if emb_config.enabled {
        let client = super::embeddings::create_shared_client(emb_config);
        let engine = engine.with_embedding_client(client).await;
        Ok(Arc::new(RwLock::new(engine)))
    } else {
        Ok(Arc::new(RwLock::new(engine)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_empty_query() {
        let engine = SearchEngine {
            entities: vec![],
            name_index: HashMap::new(),
            id_index: HashMap::new(),
            tfidf: TfIdfIndex::new(),
            embedding_client: None,
            version: "test".into(),
        };
        let results = engine.search("", "individual", 75.0, 10);
        assert!(results.is_empty());
    }
}
