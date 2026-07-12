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

/// TF-IDF index for term weighting in name matching.
/// Rare terms (e.g. "Maduro") get higher weight, common terms (e.g. "Ltd") get lower.
pub struct TfIdfIndex {
    /// Document frequency: how many entities contain this term
    doc_freq: HashMap<String, usize>,
    /// Total number of documents (entities)
    total_docs: usize,
    /// Smoothing factor (k) in IDF formula: log((N + k) / (df + k))
    smoothing: f64,
    /// Floor for IDF values
    min_idf: f64,
    /// Ceiling for IDF values
    max_idf: f64,
    /// Whether TF-IDF is enabled
    enabled: bool,
}

impl TfIdfIndex {
    pub fn new() -> Self {
        Self {
            doc_freq: HashMap::new(),
            total_docs: 0,
            smoothing: read_f64("TFIDF_SMOOTHING", 1.0),
            min_idf: read_f64("TFIDF_MIN_IDF", 0.1),
            max_idf: read_f64("TFIDF_MAX_IDF", 10.0),
            enabled: std::env::var("TFIDF_ENABLED")
                .map(|v| v == "true" || v == "1")
                .unwrap_or(false),
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Add a document (entity name tokens) to the index.
    pub fn add_document(&mut self, terms: &[String]) {
        self.total_docs += 1;
        let unique: std::collections::HashSet<&String> = terms.iter().collect();
        for term in unique {
            *self.doc_freq.entry(term.clone()).or_insert(0) += 1;
        }
    }

    /// Finalize the index (called after all documents are added).
    pub fn finalize(&mut self) {
        // No-op for now, but could pre-compute IDF values
    }

    /// Get IDF weight for a term.
    /// IDF = log((N + k) / (df + k)), clamped to [min_idf, max_idf]
    pub fn idf(&self, term: &str) -> f64 {
        if !self.enabled || self.total_docs == 0 {
            return 1.0;
        }
        let df = self.doc_freq.get(term).copied().unwrap_or(0) as f64;
        let idf = ((self.total_docs as f64 + self.smoothing) / (df + self.smoothing)).ln();
        idf.clamp(self.min_idf, self.max_idf)
    }

    /// Get weights for a list of terms.
    pub fn get_weights(&self, terms: &[String]) -> Vec<f64> {
        terms.iter().map(|t| self.idf(t)).collect()
    }
}

impl Default for TfIdfIndex {
    fn default() -> Self {
        Self::new()
    }
}

fn read_f64(env: &str, default: f64) -> f64 {
    std::env::var(env)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_idf_rare_vs_common() {
        let mut index = TfIdfIndex::new();
        index.enabled = true;
        index.total_docs = 100;
        // "maduro" appears in 1 entity
        index.doc_freq.insert("maduro".into(), 1);
        // "ltd" appears in 50 entities
        index.doc_freq.insert("ltd".into(), 50);

        let rare = index.idf("maduro");
        let common = index.idf("ltd");
        assert!(rare > common, "rare term should have higher IDF: {} vs {}", rare, common);
    }

    #[test]
    fn test_idf_disabled() {
        let index = TfIdfIndex::new();
        assert!(!index.enabled());
        assert_eq!(index.idf("anything"), 1.0);
    }
}
