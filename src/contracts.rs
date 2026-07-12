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

use serde::{Deserialize, Serialize};
use serde_json::Value;

// ─── NATS subjects ─────────────────────────────────────────────

#[allow(dead_code)]
pub const SUBJECT_SCREEN_REQUEST: &str = "compliance.screen.request";
#[allow(dead_code)]
pub const SUBJECT_SCREEN_REPLY_PREFIX: &str = "compliance.screen.reply.";
#[allow(dead_code)]
pub const SUBJECT_IMPORT_TRIGGER: &str = "compliance.import.trigger";
#[allow(dead_code)]
pub const SUBJECT_IMPORT_STATUS: &str = "compliance.import.status";
#[allow(dead_code)]
pub const SUBJECT_EVENT_IMPORT_STATUS: &str = "events.compliance.import.status";
#[allow(dead_code)]
pub const SUBJECT_ENTITY_FLAGGED: &str = "compliance.entity.flagged";
#[allow(dead_code)]
pub const STREAM_COMPLIANCE: &str = "COMPLIANCE";

// ─── Screening DTOs (mirror of shared/contracts/compliance.go) ──

#[derive(Debug, Clone, Deserialize)]
pub struct ScreenRequest {
    pub request_id: String,
    pub screen_type: String,
    pub query_text: String,
    #[serde(default)]
    pub query_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query_country: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query_address: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub org_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_id: Option<String>,
    #[serde(default)]
    pub threshold: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScreenMatch {
    pub entity_id: String,
    pub source: String,
    pub primary_name: String,
    pub entity_type: String,
    pub match_score: f64,
    pub match_type: String,
    pub matched_field: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference_number: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub match_breakdown: Option<MatchBreakdown>,
}

/// Detailed breakdown of how a match score was computed.
/// Used for audit trail and admin UI visualization.
#[derive(Debug, Clone, Serialize)]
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

#[derive(Debug, Clone, Serialize)]
pub struct ScreenResponse {
    pub request_id: String,
    pub status: String,
    pub match_count: usize,
    pub best_score: f64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub matches: Vec<ScreenMatch>,
    pub response_time_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

// ─── Import DTOs ───────────────────────────────────────────────

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub struct ImportTriggerRequest {
    pub source: String, // "ofac", "eu", "un", or "all"
}

#[derive(Debug, Clone, Serialize)]
pub struct ImportStatusEvent {
    pub source: String,
    pub status: String, // completed, failed
    pub trigger_type: String, // startup, cron, manual
    pub entities_parsed: i64,
    pub entities_upserted: i64,
    pub entities_new: i64,
    pub entities_updated: i64,
    pub entities_deactivated: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
    pub duration_ms: i64,
    pub started_at: String,
    pub completed_at: String,
}
