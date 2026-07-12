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

use crate::contracts::{ScreenMatch, MatchBreakdown as ContractMatchBreakdown};
use super::embeddings::{cosine_similarity, is_cross_script, Embedding};
use super::jaro_winkler::{best_pair_combination, best_pair_combination_weighted, jw_similarity};
use super::prepared::PreparedFields;
use super::tfidf::TfIdfIndex;

/// Weight for cross-script embedding boost (applied as multiplier on name_score).
const CROSS_SCRIPT_EMBEDDING_WEIGHT: f64 = 0.15;

/// Weights for different scoring categories (from watchman model).
const WEIGHT_CRITICAL_ID: f64 = 50.0;
const WEIGHT_NAME: f64 = 35.0;
const WEIGHT_ADDRESS: f64 = 25.0;
const WEIGHT_SUPPORTING: f64 = 15.0;

/// Penalty multipliers for final score.
const LOW_COVERAGE_MULTIPLIER: f64 = 0.95;
const MIN_REQUIRED_FIELDS_MULTIPLIER: f64 = 0.90;
const NAME_ONLY_MULTIPLIER: f64 = 0.95;

/// Minimum match score threshold (0.0–1.0) to be considered a match.
const MIN_MATCH_THRESHOLD: f64 = 0.60;

/// Result of a single entity search.
pub struct SearchResult {
    pub entity_id: String,
    pub source: String,
    pub primary_name: String,
    pub entity_type: String,
    pub match_score: f64,
    pub match_type: String,
    pub matched_field: String,
    pub program: Option<String>,
    pub reference_number: Option<String>,
    pub aliases: Vec<String>,
    pub breakdown: MatchBreakdown,
}

/// Detailed breakdown of how the final score was computed.
#[derive(Clone, Debug, serde::Serialize)]
pub struct MatchBreakdown {
    pub name_score: f64,
    pub name_weight: f64,
    pub id_score: Option<f64>,
    pub id_weight: f64,
    pub address_score: Option<f64>,
    pub address_weight: f64,
    pub supporting_score: Option<f64>,
    pub supporting_weight: f64,
    pub final_score: f64,
    pub matched_fields: Vec<String>,
    pub penalties_applied: Vec<String>,
}

/// Score a query against an indexed entity.
pub fn score_entity(
    query_name: &str,
    query_terms: &[String],
    query_address: Option<&str>,
    query_id: Option<&str>,
    query_embedding: Option<&Embedding>,
    entity_name: &str,
    entity_prepared: &PreparedFields,
    entity_program: Option<&str>,
    entity_ref: Option<&str>,
    entity_source: &str,
    entity_id: &str,
    entity_type: &str,
    entity_aliases: &[String],
    tfidf: Option<&TfIdfIndex>,
) -> Option<SearchResult> {
    let mut matched_fields = Vec::new();
    let mut penalties = Vec::new();

    // ─── 1. Critical ID match (short-circuit) ──────────────────
    if let Some(qid) = query_id {
        let qid_lower = qid.to_lowercase();
        for id_field in &entity_prepared.id_fields {
            if id_field.normalized_key == qid_lower {
                return Some(SearchResult {
                    entity_id: entity_id.to_string(),
                    source: entity_source.to_string(),
                    primary_name: entity_name.to_string(),
                    entity_type: entity_type.to_string(),
                    match_score: 100.0,
                    match_type: "exact_id".into(),
                    matched_field: format!("id:{}", id_field.id_type),
                    program: entity_program.map(|s| s.to_string()),
                    reference_number: entity_ref.map(|s| s.to_string()),
                    aliases: entity_aliases.to_vec(),
                    breakdown: MatchBreakdown {
                        name_score: 0.0,
                        name_weight: WEIGHT_NAME,
                        id_score: Some(1.0),
                        id_weight: WEIGHT_CRITICAL_ID,
                        address_score: None,
                        address_weight: WEIGHT_ADDRESS,
                        supporting_score: None,
                        supporting_weight: WEIGHT_SUPPORTING,
                        final_score: 1.0,
                        matched_fields: vec![format!("id:{}", id_field.id_type)],
                        penalties_applied: vec![],
                    },
                });
            }
        }
    }

    // ─── 2. Name comparison ─────────────────────────────────────
    let name_score = if let Some(tfidf) = tfidf {
        if tfidf.enabled() {
            let query_weights = tfidf.get_weights(query_terms);
            // Primary name
            let mut best = best_pair_combination_weighted(
                query_terms,
                &entity_prepared.name_fields,
                &query_weights,
                &tfidf.get_weights(&entity_prepared.name_fields),
            );
            // Alt names
            for alt_fields in &entity_prepared.alt_name_fields {
                let alt_score = best_pair_combination_weighted(
                    query_terms,
                    alt_fields,
                    &query_weights,
                    &tfidf.get_weights(alt_fields),
                );
                if alt_score > best {
                    best = alt_score;
                }
            }
            // Historical names (with penalty)
            for hist in &entity_prepared.historical_name_fields {
                let hist_score = best_pair_combination_weighted(
                    query_terms,
                    &hist.terms,
                    &query_weights,
                    &tfidf.get_weights(&hist.terms),
                ) * 0.95;
                if hist_score > best {
                    best = hist_score;
                }
            }
            best
        } else {
            compute_name_score(query_terms, &entity_prepared)
        }
    } else {
        compute_name_score(query_terms, &entity_prepared)
    };

    if name_score > 0.6 {
        matched_fields.push("name".into());
    }

    // ─── 2b. Cross-script embedding boost ──────────────────────
    // When query and entity names use different scripts (e.g. Latin vs Cyrillic),
    // Jaro-Winkler alone is unreliable. Use embedding cosine similarity as a boost.
    let mut cross_script_boost = 0.0_f64;
    if let Some(q_emb) = query_embedding {
        if let Some(ref e_emb) = entity_prepared.name_embedding {
            if is_cross_script(query_name, entity_name) {
                let emb_sim = cosine_similarity(q_emb, e_emb);
                if emb_sim > 0.5 {
                    cross_script_boost = emb_sim * CROSS_SCRIPT_EMBEDDING_WEIGHT;
                    matched_fields.push("cross_script_embedding".into());
                }
            }
        }
    }

    let name_score = (name_score + cross_script_boost).min(1.0);

    // ─── 3. Address comparison (with transliteration) ─────────
    let address_score = if let Some(q_addr) = query_address {
        let q_lower = q_addr.to_lowercase();
        let q_transliterated = super::address::transliterate(&q_lower);
        let q_tokens: Vec<String> = q_transliterated.split_whitespace()
            .filter(|w| !w.is_empty())
            .map(|s| s.to_string())
            .collect();

        let mut best_addr = 0.0_f64;
        for addr in &entity_prepared.address_fields {
            let mut addr_score = 0.0_f64;
            let mut fields_compared = 0;

            // Country (normalized alpha-2 comparison)
            if !addr.country_code.is_empty() {
                let q_country = super::address::normalize_country(&q_lower);
                if !q_country.is_empty() {
                    if addr.country_code == q_country {
                        addr_score += 1.0;
                    } else {
                        // Different country — skip this address entirely
                        continue;
                    }
                    fields_compared += 1;
                }
            }

            // City (transliterated Jaro-Winkler)
            if !addr.city_transliterated.is_empty() {
                let q_city_trans = super::address::transliterate(&q_lower);
                let city_score = jw_similarity(&q_city_trans, &addr.city_transliterated);
                if city_score > 0.7 {
                    addr_score += city_score;
                    fields_compared += 1;
                }
            }

            // Address line tokens (transliterated)
            if !addr.address_tokens.is_empty() && !q_tokens.is_empty() {
                let line_score = best_pair_combination(&q_tokens, &addr.address_tokens);
                if line_score > 0.5 {
                    addr_score += line_score;
                    fields_compared += 1;
                }
            }

            if fields_compared > 0 {
                let normalized = addr_score / fields_compared as f64;
                if normalized > best_addr {
                    best_addr = normalized;
                }
            }
        }
        if best_addr > 0.5 {
            matched_fields.push("address".into());
            Some(best_addr)
        } else {
            None
        }
    } else {
        None
    };

    // ─── 4. Supporting info (titles, birth dates) ──────────────
    // For now, we don't have query-side supporting info, so skip
    let supporting_score: Option<f64> = None;

    // ─── 5. Compute weighted final score ────────────────────────
    let mut total_weight = 0.0_f64;
    let mut total_score = 0.0_f64;

    // Name (always present)
    total_weight += WEIGHT_NAME;
    total_score += name_score * WEIGHT_NAME;

    // ID (if matched)
    let id_score: Option<f64> = None; // Already handled by short-circuit above
    if let Some(id) = id_score {
        total_weight += WEIGHT_CRITICAL_ID;
        total_score += id * WEIGHT_CRITICAL_ID;
    }

    // Address (if available)
    if let Some(addr) = address_score {
        total_weight += WEIGHT_ADDRESS;
        total_score += addr * WEIGHT_ADDRESS;
    }

    // Supporting (if available)
    if let Some(supp) = supporting_score {
        total_weight += WEIGHT_SUPPORTING;
        total_score += supp * WEIGHT_SUPPORTING;
    }

    let mut final_score = if total_weight > 0.0 {
        total_score / total_weight
    } else {
        0.0
    };

    // ─── 6. Apply penalty multipliers ───────────────────────────
    // Name-only penalty: if no address or ID provided
    if address_score.is_none() && id_score.is_none() {
        final_score *= NAME_ONLY_MULTIPLIER;
        penalties.push("name_only".into());
    }

    // Low coverage: if query has very few terms
    if query_terms.len() < 2 {
        final_score *= LOW_COVERAGE_MULTIPLIER;
        penalties.push("low_coverage".into());
    }

    // Min required fields: if only name, no other fields
    if address_score.is_none() && id_score.is_none() && supporting_score.is_none() {
        final_score *= MIN_REQUIRED_FIELDS_MULTIPLIER;
        penalties.push("min_required_fields".into());
    }

    if final_score < MIN_MATCH_THRESHOLD {
        return None;
    }

    let match_type = if final_score >= 0.99 {
        "exact"
    } else if final_score >= 0.85 {
        "high_confidence"
    } else {
        "fuzzy"
    };

    Some(SearchResult {
        entity_id: entity_id.to_string(),
        source: entity_source.to_string(),
        primary_name: entity_name.to_string(),
        entity_type: entity_type.to_string(),
        match_score: final_score * 100.0,
        match_type: match_type.into(),
        matched_field: matched_fields.join(","),
        program: entity_program.map(|s| s.to_string()),
        reference_number: entity_ref.map(|s| s.to_string()),
        aliases: entity_aliases.to_vec(),
        breakdown: MatchBreakdown {
            name_score,
            name_weight: WEIGHT_NAME,
            id_score,
            id_weight: WEIGHT_CRITICAL_ID,
            address_score,
            address_weight: WEIGHT_ADDRESS,
            supporting_score,
            supporting_weight: WEIGHT_SUPPORTING,
            final_score,
            matched_fields,
            penalties_applied: penalties,
        },
    })
}

/// Compute name score without TF-IDF (plain Jaro-Winkler).
fn compute_name_score(query_terms: &[String], prepared: &PreparedFields) -> f64 {
    // Primary name
    let mut best = best_pair_combination(query_terms, &prepared.name_fields);

    // Alt names
    for alt_fields in &prepared.alt_name_fields {
        let alt_score = best_pair_combination(query_terms, alt_fields);
        if alt_score > best {
            best = alt_score;
        }
    }

    // Historical names (with 0.95 penalty)
    for hist in &prepared.historical_name_fields {
        let hist_score = best_pair_combination(query_terms, &hist.terms) * 0.95;
        if hist_score > best {
            best = hist_score;
        }
    }

    best
}

/// Convert SearchResult to ScreenMatch contract.
impl SearchResult {
    pub fn to_screen_match(&self) -> ScreenMatch {
        ScreenMatch {
            entity_id: self.entity_id.clone(),
            source: self.source.clone(),
            primary_name: self.primary_name.clone(),
            entity_type: self.entity_type.clone(),
            match_score: self.match_score,
            match_type: self.match_type.clone(),
            matched_field: self.matched_field.clone(),
            program: self.program.clone(),
            reference_number: self.reference_number.clone(),
            aliases: self.aliases.clone(),
            match_breakdown: Some(ContractMatchBreakdown {
                name_score: self.breakdown.name_score,
                name_weight: self.breakdown.name_weight,
                id_score: self.breakdown.id_score,
                id_weight: self.breakdown.id_weight,
                address_score: self.breakdown.address_score,
                address_weight: self.breakdown.address_weight,
                supporting_score: self.breakdown.supporting_score,
                supporting_weight: self.breakdown.supporting_weight,
                final_score: self.breakdown.final_score,
                matched_fields: self.breakdown.matched_fields.clone(),
                penalties_applied: self.breakdown.penalties_applied.clone(),
            }),
        }
    }
}
