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
use sqlx::PgPool;
use std::time::Instant;
use tracing::debug;

use crate::contracts::{ScreenMatch, ScreenRequest, ScreenResponse};
use crate::search::index::SharedSearchEngine;

/// Screen a name against the in-memory search index.
/// Falls back to empty results if the index is not yet built.
/// Writes audit log to PostgreSQL after each screening.
pub async fn screen(
    engine: &SharedSearchEngine,
    pool: &PgPool,
    request: &ScreenRequest,
    max_results: i64,
) -> Result<ScreenResponse> {
    let start = Instant::now();
    let threshold = request.threshold.unwrap_or(75.0);
    let max = max_results as usize;

    let search_engine = engine.read().await;

    // If index is empty, return clear
    if search_engine.len() == 0 {
        debug!("[screen] index empty, returning clear for '{}'", request.query_text);
        return Ok(ScreenResponse {
            request_id: request.request_id.clone(),
            status: "clear".into(),
            match_count: 0,
            best_score: 0.0,
            matches: vec![],
            response_time_ms: start.elapsed().as_millis() as u64,
            error: None,
        });
    }

    // Build combined address string from query_country + query_address
    let query_address: Option<String> = match (&request.query_country, &request.query_address) {
        (Some(country), Some(addr)) => Some(format!("{} {}", country, addr)),
        (Some(country), None) => Some(country.clone()),
        (None, Some(addr)) => Some(addr.clone()),
        (None, None) => None,
    };

    // Run in-memory search (async for embedding support)
    let results = search_engine.search_async(
        &request.query_text,
        &request.query_type,
        query_address.as_deref(),
        threshold,
        max,
    ).await;

    if results.is_empty() {
        debug!("[screen] no match for '{}'", request.query_text);
        let response = ScreenResponse {
            request_id: request.request_id.clone(),
            status: "clear".into(),
            match_count: 0,
            best_score: 0.0,
            matches: vec![],
            response_time_ms: start.elapsed().as_millis() as u64,
            error: None,
        };
        crate::audit::save_screening_log(pool, request, &response).await
            .map_err(|e| {
                tracing::warn!("[screen] audit log write failed: {}", e);
            }).ok();
        return Ok(response);
    }

    let best_score = results.iter()
        .map(|r| r.match_score)
        .fold(0.0_f64, f64::max);

    let matches: Vec<ScreenMatch> = results.iter().map(|r| r.to_screen_match()).collect();

    debug!(
        "[screen] {} results for '{}' (best: {:.2}) in {}ms",
        matches.len(),
        request.query_text,
        best_score,
        start.elapsed().as_millis()
    );

    let response = ScreenResponse {
        request_id: request.request_id.clone(),
        status: "potential_match".into(),
        match_count: matches.len(),
        best_score,
        matches,
        response_time_ms: start.elapsed().as_millis() as u64,
        error: None,
    };
    crate::audit::save_screening_log(pool, request, &response).await
        .map_err(|e| {
            tracing::warn!("[screen] audit log write failed: {}", e);
        }).ok();
    Ok(response)
}
