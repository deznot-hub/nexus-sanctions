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

use anyhow::Result;
use std::env;
use std::sync::Arc;
use tokio::sync::RwLock;
use tracing::{info, warn};

/// Configuration for the embedding client (OpenAI-compatible API).
/// Works with: OpenAI, OpenRouter, Azure OpenAI, Ollama, LMStudio, etc.
#[derive(Clone, Debug)]
pub struct EmbeddingConfig {
    pub base_url: String,
    pub model: String,
    pub api_key: String,
    pub enabled: bool,
    pub timeout_secs: u64,
}

impl EmbeddingConfig {
    pub fn from_env() -> Self {
        Self {
            base_url: env::var("EMBEDDINGS_BASE_URL")
                .unwrap_or_else(|_| "https://api.openai.com/v1".into()),
            model: env::var("EMBEDDINGS_MODEL")
                .unwrap_or_else(|_| "text-embedding-3-small".into()),
            api_key: env::var("EMBEDDINGS_API_KEY")
                .unwrap_or_default(),
            enabled: env::var("EMBEDDINGS_ENABLED")
                .map(|v| v == "true" || v == "1")
                .unwrap_or(false),
            timeout_secs: env::var("EMBEDDINGS_TIMEOUT_SECS")
                .unwrap_or_else(|_| "30".into())
                .parse()
                .unwrap_or(30),
        }
    }
}

/// Detect the dominant script of a string.
/// Returns one of: "latin", "cyrillic", "arabic", "cjk", "mixed", "unknown".
pub fn detect_script(s: &str) -> &'static str {
    let mut latin = 0u32;
    let mut cyrillic = 0u32;
    let mut arabic = 0u32;
    let mut cjk = 0u32;

    for ch in s.chars() {
        if ch.is_ascii_alphabetic() {
            latin += 1;
        } else if ('\u{0400}'..='\u{04FF}').contains(&ch) {
            cyrillic += 1;
        } else if ('\u{0600}'..='\u{06FF}').contains(&ch) {
            arabic += 1;
        } else if ('\u{4E00}'..='\u{9FFF}').contains(&ch) {
            cjk += 1;
        }
    }

    let max = latin.max(cyrillic).max(arabic).max(cjk);
    if max == 0 {
        return "unknown";
    }
    if max == latin {
        "latin"
    } else if max == cyrillic {
        "cyrillic"
    } else if max == arabic {
        "arabic"
    } else {
        "cjk"
    }
}

/// Check if two scripts are different (requiring cross-script matching).
pub fn is_cross_script(a: &str, b: &str) -> bool {
    let sa = detect_script(a);
    let sb = detect_script(b);
    sa != sb && sa != "unknown" && sb != "unknown" && sa != "mixed" && sb != "mixed"
}

/// Embedding vector (f32 components).
pub type Embedding = Vec<f32>;

/// Client for OpenAI-compatible embedding API.
/// Supports: OpenAI, OpenRouter, Azure, Ollama, LMStudio, etc.
/// Caches embeddings to avoid re-computing for the same text.
pub struct EmbeddingClient {
    config: EmbeddingConfig,
    http: reqwest::Client,
    cache: Arc<RwLock<lru::LruCache<String, Embedding>>>,
}

impl EmbeddingClient {
    pub fn new(config: EmbeddingConfig) -> Self {
        let cache = lru::LruCache::new(
            std::num::NonZero::new(
                env::var("EMBEDDING_CACHE_SIZE")
                    .unwrap_or_else(|_| "10000".into())
                    .parse()
                    .unwrap_or(10000)
            ).unwrap_or(std::num::NonZero::new(10000).unwrap()),
        );
        let timeout = std::time::Duration::from_secs(config.timeout_secs);
        Self {
            config,
            http: reqwest::Client::builder()
                .timeout(timeout)
                .build()
                .unwrap_or_default(),
            cache: Arc::new(RwLock::new(cache)),
        }
    }

    /// Get embedding for a text string, using cache if available.
    pub async fn embed(&self, text: &str) -> Result<Embedding> {
        let key = text.to_lowercase();
        {
            let cache = self.cache.read().await;
            if let Some(emb) = cache.peek(&key) {
                return Ok(emb.clone());
            }
        }

        let emb = self.fetch_embedding(&key).await?;
        {
            let mut cache = self.cache.write().await;
            cache.put(key, emb.clone());
        }
        Ok(emb)
    }

    /// Get embeddings for multiple texts in a single batch request.
    #[allow(dead_code)]
    pub async fn embed_batch(&self, texts: &[&str]) -> Result<Vec<Embedding>> {
        if !self.config.enabled {
            return Ok(texts.iter().map(|_| Vec::new()).collect());
        }

        let mut results = Vec::with_capacity(texts.len());
        let mut to_fetch = Vec::new();
        let mut indices = Vec::new();

        // Check cache first
        {
            let cache = self.cache.read().await;
            for (i, text) in texts.iter().enumerate() {
                let key = text.to_lowercase();
                if let Some(emb) = cache.peek(&key) {
                    results.push((i, emb.clone()));
                } else {
                    to_fetch.push(*text);
                    indices.push(i);
                }
            }
        }

        if to_fetch.is_empty() {
            results.sort_by_key(|(i, _)| *i);
            return Ok(results.into_iter().map(|(_, e)| e).collect());
        }

        // Fetch uncached embeddings
        for text in &to_fetch {
            match self.fetch_embedding(&text.to_lowercase()).await {
                Ok(emb) => {
                    let mut cache = self.cache.write().await;
                    cache.put(text.to_lowercase(), emb.clone());
                    results.push((indices[to_fetch.iter().position(|t| *t == *text).unwrap()], emb));
                }
                Err(e) => {
                    warn!("[embeddings] failed to embed '{}': {}", text, e);
                    results.push((indices[to_fetch.iter().position(|t| *t == *text).unwrap()], Vec::new()));
                }
            }
        }

        results.sort_by_key(|(i, _)| *i);
        Ok(results.into_iter().map(|(_, e)| e).collect())
    }

    async fn fetch_embedding(&self, text: &str) -> Result<Embedding> {
        if !self.config.enabled {
            return Ok(Vec::new());
        }

        let url = format!("{}/embeddings", self.config.base_url);
        let body = serde_json::json!({
            "model": self.config.model,
            "input": text,
        });

        let mut req = self.http
            .post(&url)
            .header("Content-Type", "application/json")
            .body(serde_json::to_vec(&body).unwrap_or_default());

        if !self.config.api_key.is_empty() {
            req = req.header("Authorization", format!("Bearer {}", self.config.api_key));
        }

        let resp = req.send().await?;

        if !resp.status().is_success() {
            anyhow::bail!("Embedding API returned HTTP {}", resp.status());
        }

        let json: serde_json::Value = resp.json().await?;

        // OpenAI-compatible format: {"data": [{"embedding": [...]}]}
        let embedding = json.get("data")
            .and_then(|d| d.get(0))
            .and_then(|d| d.get("embedding"))
            .and_then(|v| v.as_array())
            .map(|arr| arr.iter().filter_map(|f| f.as_f64().map(|v| v as f32)).collect())
            .unwrap_or_default();

        Ok(embedding)
    }

    pub fn is_enabled(&self) -> bool {
        self.config.enabled
    }
}

/// Cosine similarity between two embedding vectors.
pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f64 {
    if a.is_empty() || b.is_empty() || a.len() != b.len() {
        return 0.0;
    }

    let dot: f64 = a.iter().zip(b.iter())
        .map(|(x, y)| (*x as f64) * (*y as f64))
        .sum();

    let norm_a: f64 = a.iter().map(|x| (*x as f64).powi(2)).sum::<f64>().sqrt();
    let norm_b: f64 = b.iter().map(|x| (*x as f64).powi(2)).sum::<f64>().sqrt();

    if norm_a == 0.0 || norm_b == 0.0 {
        return 0.0;
    }

    dot / (norm_a * norm_b)
}

/// Shared embedding client (Arc-wrapped for thread-safe access).
pub type SharedEmbeddingClient = Arc<EmbeddingClient>;

/// Create a shared embedding client from config.
pub fn create_shared_client(config: EmbeddingConfig) -> SharedEmbeddingClient {
    if config.enabled {
        info!(
            "[embeddings] enabled: model={}, url={}",
            config.model, config.base_url
        );
    } else {
        //
        info!("[embeddings] disabled (set EMBEDDINGS_ENABLED=true to enable)");
    }
    Arc::new(EmbeddingClient::new(config))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_detect_script_latin() {
        assert_eq!(detect_script("John Smith"), "latin");
    }

    #[test]
    fn test_detect_script_cyrillic() {
        assert_eq!(detect_script("Иван Иванов"), "cyrillic");
    }

    #[test]
    fn test_detect_script_arabic() {
        assert_eq!(detect_script("محمد علي"), "arabic");
    }

    #[test]
    fn test_detect_script_cjk() {
        assert_eq!(detect_script("张三"), "cjk");
    }

    #[test]
    fn test_is_cross_script() {
        assert!(is_cross_script("John Smith", "Иван Иванов"));
        assert!(is_cross_script("John Smith", "محمد علي"));
        assert!(!is_cross_script("John Smith", "Jane Doe"));
    }

    #[test]
    fn test_cosine_similarity_identical() {
        let a = vec![1.0, 2.0, 3.0];
        assert!((cosine_similarity(&a, &a) - 1.0).abs() < 0.0001);
    }

    #[test]
    fn test_cosine_similarity_orthogonal() {
        let a = vec![1.0, 0.0];
        let b = vec![0.0, 1.0];
        assert!((cosine_similarity(&a, &b)).abs() < 0.0001);
    }

    #[test]
    fn test_cosine_similarity_empty() {
        assert_eq!(cosine_similarity(&[], &[]), 0.0);
    }
}
