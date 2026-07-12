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

use strsim::jaro_winkler;

/// Configuration for Jaro-Winkler matching.
#[allow(dead_code)]
pub struct JaroConfig {
    pub boost_threshold: f64,
    pub prefix_size: usize,
    pub length_diff_cutoff_factor: f64,
    pub length_diff_penalty_weight: f64,
    pub different_letter_penalty_weight: f64,
    pub unmatched_index_token_weight: f64,
    pub adjacent_similarity_positions: usize,
    pub exact_match_favoritism: f64,
}

impl Default for JaroConfig {
    fn default() -> Self {
        Self {
            boost_threshold: read_f64("JARO_WINKLER_BOOST_THRESHOLD", 0.7),
            prefix_size: read_env_usize("JARO_WINKLER_PREFIX_SIZE", 4),
            length_diff_cutoff_factor: read_f64("LENGTH_DIFFERENCE_CUTOFF_FACTOR", 0.9),
            length_diff_penalty_weight: read_f64("LENGTH_DIFFERENCE_PENALTY_WEIGHT", 0.3),
            different_letter_penalty_weight: read_f64("DIFFERENT_LETTER_PENALTY_WEIGHT", 0.9),
            unmatched_index_token_weight: read_f64("UNMATCHED_INDEX_TOKEN_WEIGHT", 0.05),
            adjacent_similarity_positions: read_env_usize("ADJACENT_SIMILARITY_POSITIONS", 3),
            exact_match_favoritism: read_f64("EXACT_MATCH_FAVORITISM", 0.0),
        }
    }
}

fn read_f64(env: &str, default: f64) -> f64 {
    std::env::var(env)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

fn read_env_usize(env: &str, default: usize) -> usize {
    std::env::var(env)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

/// Compute Jaro-Winkler similarity between two strings.
/// Returns 0.0–1.0.
pub fn jw_similarity(a: &str, b: &str) -> f64 {
    if a == b {
        return 1.0;
    }
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    jaro_winkler(a, b)
}

/// Best-pair combination matching between query terms and index terms.
/// For each query term, find the best matching index term (by Jaro-Winkler),
/// then compute a weighted average score.
///
/// This mirrors moov-io/watchman's `BestPairCombinationJaroWinkler`.
pub fn best_pair_combination(query_terms: &[String], index_terms: &[String]) -> f64 {
    if index_terms.is_empty() || query_terms.is_empty() {
        return 0.0;
    }

    let config = JaroConfig::default();

    // Build a matrix of scores: query_term[i] vs index_term[j]
    let mut scores = vec![vec![0.0_f64; index_terms.len()]; query_terms.len()];
    for (i, qt) in query_terms.iter().enumerate() {
        for (j, it) in index_terms.iter().enumerate() {
            let raw = jw_similarity(qt, it);
            scores[i][j] = apply_term_penalties(raw, qt, it, &config);
        }
    }

    // Greedy best-pair assignment: for each query term, pick the best unmatched index term
    let mut used_index = vec![false; index_terms.len()];
    let mut total_score = 0.0_f64;
    let mut matched_count = 0usize;

    // Sort query terms by their best possible score descending (match most distinctive first)
    let mut query_order: Vec<usize> = (0..query_terms.len()).collect();
    query_order.sort_by(|&a, &b| {
        let best_a = scores[a].iter().cloned().fold(0.0_f64, f64::max);
        let best_b = scores[b].iter().cloned().fold(0.0_f64, f64::max);
        best_b.partial_cmp(&best_a).unwrap_or(std::cmp::Ordering::Equal)
    });

    for &qi in &query_order {
        let best_j = (0..index_terms.len())
            .filter(|&j| !used_index[j])
            .max_by(|&a, &b| scores[qi][a].partial_cmp(&scores[qi][b]).unwrap_or(std::cmp::Ordering::Equal))
            .unwrap_or(0);

        if !used_index[best_j] {
            total_score += scores[qi][best_j];
            used_index[best_j] = true;
            matched_count += 1;
        }
    }

    // Penalty for unmatched index terms (query has fewer terms than index)
    let unmatched_index = index_terms.len() - matched_count;
    if unmatched_index > 0 {
        total_score -= config.unmatched_index_token_weight * unmatched_index as f64;
    }

    // Normalize by query term count — if all query terms match, score should be high
    // regardless of how many extra terms the indexed name has.
    let denominator = query_terms.len() as f64;
    let normalized = total_score / denominator;

    // Apply exact match favoritism
    if query_terms == index_terms {
        return (1.0 + config.exact_match_favoritism).min(1.0);
    }

    normalized.max(0.0).min(1.0)
}

/// Best-pair combination with optional TF-IDF weighting.
pub fn best_pair_combination_weighted(
    query_terms: &[String],
    index_terms: &[String],
    query_weights: &[f64],
    index_weights: &[f64],
) -> f64 {
    if index_terms.is_empty() || query_terms.is_empty() {
        return 0.0;
    }

    let config = JaroConfig::default();

    let mut scores = vec![vec![0.0_f64; index_terms.len()]; query_terms.len()];
    for (i, qt) in query_terms.iter().enumerate() {
        for (j, it) in index_terms.iter().enumerate() {
            let raw = jw_similarity(qt, it);
            let penalized = apply_term_penalties(raw, qt, it, &config);
            // Weight by TF-IDF of both terms
            let qw = query_weights.get(i).copied().unwrap_or(1.0);
            let iw = index_weights.get(j).copied().unwrap_or(1.0);
            scores[i][j] = penalized * (qw * iw).sqrt();
        }
    }

    let mut used_index = vec![false; index_terms.len()];
    let mut total_weight = 0.0_f64;
    let mut total_score = 0.0_f64;

    let mut query_order: Vec<usize> = (0..query_terms.len()).collect();
    query_order.sort_by(|&a, &b| {
        let best_a = scores[a].iter().cloned().fold(0.0_f64, f64::max);
        let best_b = scores[b].iter().cloned().fold(0.0_f64, f64::max);
        best_b.partial_cmp(&best_a).unwrap_or(std::cmp::Ordering::Equal)
    });

    for &qi in &query_order {
        let best_j = (0..index_terms.len())
            .filter(|&j| !used_index[j])
            .max_by(|&a, &b| scores[qi][a].partial_cmp(&scores[qi][b]).unwrap_or(std::cmp::Ordering::Equal))
            .unwrap_or(0);

        if !used_index[best_j] {
            let qw = query_weights.get(qi).copied().unwrap_or(1.0);
            let iw = index_weights.get(best_j).copied().unwrap_or(1.0);
            let weight = (qw * iw).sqrt();
            total_score += scores[qi][best_j] * weight;
            total_weight += weight;
            used_index[best_j] = true;
        }
    }

    if total_weight > 0.0 {
        (total_score / total_weight).max(0.0).min(1.0)
    } else {
        0.0
    }
}

/// Apply per-term penalties (length difference, different first letter).
fn apply_term_penalties(raw: f64, a: &str, b: &str, config: &JaroConfig) -> f64 {
    if raw >= 1.0 {
        return 1.0;
    }

    let mut score = raw;

    // Length difference penalty
    let len_a = a.len() as f64;
    let len_b = b.len() as f64;
    let min_len = len_a.min(len_b);
    let max_len = len_a.max(len_b);
    if min_len > 0.0 && max_len / min_len > 1.0 / config.length_diff_cutoff_factor {
        let ratio = min_len / max_len;
        score *= 1.0 - config.length_diff_penalty_weight * (1.0 - ratio);
    }

    // Different first letter penalty
    let first_a = a.chars().next().map(|c| c.to_ascii_lowercase());
    let first_b = b.chars().next().map(|c| c.to_ascii_lowercase());
    if first_a != first_b {
        score *= 1.0 - config.different_letter_penalty_weight * 0.1;
    }

    score.max(0.0).min(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_exact_match() {
        assert!((jw_similarity("maduro", "maduro") - 1.0).abs() < 0.001);
    }

    #[test]
    fn test_similar_names() {
        let score = jw_similarity("maduro", "madura");
        assert!(score > 0.85, "expected >0.85, got {}", score);
    }

    #[test]
    fn test_best_pair_combination() {
        let query: Vec<String> = vec!["nicolas".into(), "maduro".into()];
        let index: Vec<String> = vec!["nicolas".into(), "maduro".into()];
        let score = best_pair_combination(&query, &index);
        assert!((score - 1.0).abs() < 0.01, "expected ~1.0, got {}", score);
    }

    #[test]
    fn test_best_pair_partial() {
        let query: Vec<String> = vec!["nicolas".into(), "maduro".into()];
        let index: Vec<String> = vec!["nicolas".into(), "moros".into()];
        let score = best_pair_combination(&query, &index);
        assert!(score > 0.5, "expected >0.5, got {}", score);
    }
}
