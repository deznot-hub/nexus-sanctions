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
use serde_json::json;
use sqlx::PgPool;

use crate::contracts::ScreenResponse;

/// Save a screening result to the audit log.
pub async fn save_screening_log(
    pool: &PgPool,
    request: &crate::contracts::ScreenRequest,
    response: &ScreenResponse,
) -> Result<()> {
    let metadata = request.metadata.as_ref().map(|v| v.clone()).unwrap_or(json!({}));
    let matches_payload = if response.matches.is_empty() {
        None
    } else {
        Some(json!(response.matches))
    };

    // Extract match breakdowns for the match_details column
    let match_details: Option<serde_json::Value> = if response.matches.is_empty() {
        None
    } else {
        let breakdowns: Vec<_> = response.matches.iter()
            .filter_map(|m| m.match_breakdown.as_ref().map(|b| json!({
                "entity_id": m.entity_id,
                "primary_name": m.primary_name,
                "match_score": m.match_score,
                "match_type": m.match_type,
                "breakdown": b,
            })))
            .collect();
        if breakdowns.is_empty() {
            None
        } else {
            Some(json!(breakdowns))
        }
    };

    let status = if response.error.is_some() {
        "error"
    } else {
        response.status.as_str()
    };

    sqlx::query(
        r#"INSERT INTO sanctions.san_screening_log
           (request_id, org_id, user_id, screen_type, query_text, query_metadata,
            match_status, match_count, best_match_score, matches_payload, match_details, response_time_ms)
           VALUES ($1, $2::uuid, $3::uuid, $4, $5, $6, $7, $8, $9, $10, $11, $12)"#,
    )
    .bind(&request.request_id)
    .bind(request.org_id.as_deref())
    .bind(request.user_id.as_deref())
    .bind(&request.screen_type)
    .bind(&request.query_text)
    .bind(&metadata)
    .bind(status)
    .bind(response.match_count as i32)
    .bind(response.best_score)
    .bind(matches_payload)
    .bind(match_details)
    .bind(response.response_time_ms as i32)
    .execute(pool)
    .await?;

    Ok(())
}
