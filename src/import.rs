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
use serde::Serialize;
use sqlx::PgPool;
use std::sync::Arc;
use tracing::{error, info, warn};

use crate::config::Config;
use crate::contracts::{ImportStatusEvent, SUBJECT_EVENT_IMPORT_STATUS};
use crate::fetcher;
use crate::nats_handler::publish_import_status;

/// Publish import status to both COMPLIANCE and EVENTS streams.
async fn publish_status(
    js: &async_nats::jetstream::Context,
    event: &ImportStatusEvent,
) {
    // COMPLIANCE stream (WorkQueue, 24h) — existing behavior
    let _ = publish_import_status(js, event).await;
    // EVENTS stream (30 days) — for admin-api consumer
    let bytes = match serde_json::to_vec(event) {
        Ok(b) => b,
        Err(_) => return,
    };
    let _ = js.publish(SUBJECT_EVENT_IMPORT_STATUS, bytes.into()).await;
}

/// Source definition: (name, url_env_key, filename)
/// Government sources are public domain. OpenSanctions is BYOK (disabled by default).
const SOURCES: &[(&str, &str, &str)] = &[
    ("ofac", "OFAC_XML_URL", "sdn_advanced.xml"),
    ("eu", "EU_XML_URL", "eu_full.xml"),
    ("un", "UN_XML_URL", "consolidated.xml"),
    ("uk_csl", "UK_CSL_URL", "uk_consolidated.xml"),
    ("us_csl", "US_CSL_URL", "consolidated.csv"),
    ("non_sdn", "NON_SDN_XML_URL", "non_sdn.xml"),
    ("fincen_311", "FINCEN_311_URL", "fincen_311.json"),
];

/// Optional sources (enabled by config flag)
const OPTIONAL_SOURCES: &[(&str, &str, &str)] = &[
    ("opensanctions", "OPENSANCTIONS_URL", "opensanctions.json"),
];

/// Result of a single source sync.
#[derive(Debug, Clone, Serialize)]
pub struct SourceResult {
    pub source: String,
    pub status: String,
    pub trigger_type: String,
    pub parsed: i64,
    pub upserted: i64,
    pub new: i64,
    pub updated: i64,
    pub deactivated: i64,
    pub duration_ms: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Count active entities for a given source.
async fn count_source_entities(pool: &PgPool, source: &str) -> i64 {
    let row: (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM sanctions.san_entities WHERE is_active = true AND source = $1",
    )
    .bind(source)
    .fetch_one(pool)
    .await
    .unwrap_or((0,));
    row.0
}

/// Get URL from config by env key name.
fn get_url<'a>(config: &'a Config, key: &str) -> &'a str {
    match key {
        "OFAC_XML_URL" => &config.ofac_xml_url,
        "EU_XML_URL" => &config.eu_xml_url,
        "UN_XML_URL" => &config.un_xml_url,
        "UK_CSL_URL" => &config.uk_csl_url,
        "US_CSL_URL" => &config.us_csl_url,
        "NON_SDN_XML_URL" => &config.non_sdn_xml_url,
        "FINCEN_311_URL" => &config.fincen_311_url,
        "OPENSANCTIONS_URL" => &config.opensanctions_url,
        _ => "",
    }
}

/// Build a SourceResult from an ImportStatusEvent.
fn event_to_result(event: &ImportStatusEvent) -> SourceResult {
    SourceResult {
        source: event.source.clone(),
        status: event.status.clone(),
        trigger_type: event.trigger_type.clone(),
        parsed: event.entities_parsed,
        upserted: event.entities_upserted,
        new: event.entities_new,
        updated: event.entities_updated,
        deactivated: event.entities_deactivated,
        duration_ms: event.duration_ms,
        reason: None,
        error: event.error_message.clone(),
    }
}

/// Sync a single source (soft mode):
/// 1. Check DB — if data exists, skip
/// 2. Check local file — if exists, import it
/// 3. Download from internet → import
pub async fn ensure_source(
    pool: &Arc<PgPool>,
    js: &async_nats::jetstream::Context,
    source: &str,
    url: &str,
    filename: &str,
    data_dir: &str,
    batch_size: usize,
    tag: &str,
) -> Result<SourceResult> {
    let trigger_type = tag.to_string();

    // Step 1: Check if data already in DB
    let db_count = count_source_entities(pool, source).await;
    if db_count > 0 {
        info!("[{}] {} already has {} entities in DB, skipping", tag, source, db_count);
        return Ok(SourceResult {
            source: source.to_string(),
            status: "skipped".to_string(),
            trigger_type,
            parsed: 0,
            upserted: 0,
            new: 0,
            updated: 0,
            deactivated: 0,
            duration_ms: 0,
            reason: Some(format!("already has {} entities in DB", db_count)),
            error: None,
        });
    }

    let dest = std::path::Path::new(data_dir).join(filename);

    // Step 2: Check local file
    if dest.exists() {
        info!("[{}] {} local file found: {}", tag, source, dest.display());
    } else {
        // Step 3: Download from internet
        info!("[{}] {} local file missing, downloading from {}", tag, source, url);
        match fetcher::download_file(url, &dest).await {
            Ok(size) => info!("[{}] {} downloaded {} bytes", tag, source, size),
            Err(e) => {
                error!("[{}] {} download failed: {}", tag, source, e);
                let now = chrono::Utc::now();
                let event = ImportStatusEvent {
                    source: source.to_string(),
                    status: "failed".into(),
                    trigger_type: tag.to_string(),
                    entities_parsed: 0,
                    entities_upserted: 0,
                    entities_new: 0,
                    entities_updated: 0,
                    entities_deactivated: 0,
                    error_message: Some(e.to_string()),
                    duration_ms: 0,
                    started_at: now.to_rfc3339(),
                    completed_at: now.to_rfc3339(),
                };
                publish_status(js, &event).await;
                return Ok(event_to_result(&event));
            }
        }
    }

    // Import into DB
    let start = std::time::Instant::now();
    let start_ts = chrono::Utc::now();
    let result = crate::etl::run_import(
        pool,
        source,
        &dest,
        &format!("local:{}", dest.display()),
        None,
        batch_size,
        tag,
    )
    .await;

    let duration_ms = start.elapsed().as_millis() as i64;
    let end_ts = chrono::Utc::now();

    match &result {
        Ok((parsed, upserted, new, updated, deactivated)) => {
            info!(
                "[{}] {} done: {} parsed, {} upserted ({} new, {} updated), {} deactivated ({}ms)",
                tag, source, parsed, upserted, new, updated, deactivated, duration_ms
            );
            let event = ImportStatusEvent {
                source: source.to_string(),
                status: "completed".into(),
                trigger_type: tag.to_string(),
                entities_parsed: *parsed,
                entities_upserted: *upserted,
                entities_new: *new,
                entities_updated: *updated,
                entities_deactivated: *deactivated,
                error_message: None,
                duration_ms,
                started_at: start_ts.to_rfc3339(),
                completed_at: end_ts.to_rfc3339(),
            };
            publish_status(js, &event).await;
            Ok(event_to_result(&event))
        }
        Err(e) => {
            error!("[{}] {} import failed: {}", tag, source, e);
            let event = ImportStatusEvent {
                source: source.to_string(),
                status: "failed".into(),
                trigger_type: tag.to_string(),
                entities_parsed: 0,
                entities_upserted: 0,
                entities_new: 0,
                entities_updated: 0,
                entities_deactivated: 0,
                error_message: Some(e.to_string()),
                duration_ms,
                started_at: start_ts.to_rfc3339(),
                completed_at: end_ts.to_rfc3339(),
            };
            publish_status(js, &event).await;
            Ok(event_to_result(&event))
        }
    }
}

/// Force sync a single source — always download and reimport.
pub async fn force_source(
    pool: &Arc<PgPool>,
    js: &async_nats::jetstream::Context,
    source: &str,
    url: &str,
    filename: &str,
    data_dir: &str,
    batch_size: usize,
    tag: &str,
) -> Result<SourceResult> {
    let dest = std::path::Path::new(data_dir).join(filename);

    info!("[{}] {} downloading from {}", tag, source, url);
    match fetcher::download_file(url, &dest).await {
        Ok(size) => info!("[{}] {} downloaded {} bytes", tag, source, size),
        Err(e) => {
            if dest.exists() {
                warn!(
                    "[{}] {} download failed, using local file: {}",
                    tag, source, e
                );
            } else {
                error!(
                    "[{}] {} download failed and no local file: {}",
                    tag, source, e
                );
                let now = chrono::Utc::now();
                let event = ImportStatusEvent {
                    source: source.to_string(),
                    status: "failed".into(),
                    trigger_type: tag.to_string(),
                    entities_parsed: 0,
                    entities_upserted: 0,
                    entities_new: 0,
                    entities_updated: 0,
                    entities_deactivated: 0,
                    error_message: Some(e.to_string()),
                    duration_ms: 0,
                    started_at: now.to_rfc3339(),
                    completed_at: now.to_rfc3339(),
                };
                publish_status(js, &event).await;
                return Ok(event_to_result(&event));
            }
        }
    }

    let start = std::time::Instant::now();
    let start_ts = chrono::Utc::now();
    let result =
        crate::etl::run_import(pool, source, &dest, url, None, batch_size, tag).await;

    let duration_ms = start.elapsed().as_millis() as i64;
    let end_ts = chrono::Utc::now();

    match &result {
        Ok((parsed, upserted, new, updated, deactivated)) => {
            info!(
                "[{}] {} done: {} parsed, {} upserted ({} new, {} updated), {} deactivated ({}ms)",
                tag, source, parsed, upserted, new, updated, deactivated, duration_ms
            );
            let event = ImportStatusEvent {
                source: source.to_string(),
                status: "completed".into(),
                trigger_type: tag.to_string(),
                entities_parsed: *parsed,
                entities_upserted: *upserted,
                entities_new: *new,
                entities_updated: *updated,
                entities_deactivated: *deactivated,
                error_message: None,
                duration_ms,
                started_at: start_ts.to_rfc3339(),
                completed_at: end_ts.to_rfc3339(),
            };
            publish_status(js, &event).await;
            Ok(event_to_result(&event))
        }
        Err(e) => {
            error!("[{}] {} import failed: {}", tag, source, e);
            let event = ImportStatusEvent {
                source: source.to_string(),
                status: "failed".into(),
                trigger_type: tag.to_string(),
                entities_parsed: 0,
                entities_upserted: 0,
                entities_new: 0,
                entities_updated: 0,
                entities_deactivated: 0,
                error_message: Some(e.to_string()),
                duration_ms,
                started_at: start_ts.to_rfc3339(),
                completed_at: end_ts.to_rfc3339(),
            };
            publish_status(js, &event).await;
            Ok(event_to_result(&event))
        }
    }
}

/// Sync all sources in soft mode (skip if DB has data).
pub async fn sync_all(
    pool: &Arc<PgPool>,
    js: &async_nats::jetstream::Context,
    config: &Config,
    tag: &str,
) -> Vec<SourceResult> {
    let mut results = Vec::new();
    let all_sources: Vec<(&str, &str, &str)> = SOURCES.iter()
        .chain(
            OPTIONAL_SOURCES.iter().filter(|(_, _, _)| config.opensanctions_enabled)
        )
        .copied()
        .collect();
    for (source, url_key, filename) in &all_sources {
        let url = get_url(config, url_key);
        if url.is_empty() {
            continue;
        }
        let result =
            ensure_source(pool, js, source, url, filename, &config.data_dir, config.batch_size, tag)
                .await;
        match result {
            Ok(r) => results.push(r),
            Err(e) => results.push(SourceResult {
                source: source.to_string(),
                status: "failed".to_string(),
                trigger_type: tag.to_string(),
                parsed: 0,
                upserted: 0,
                new: 0,
                updated: 0,
                deactivated: 0,
                duration_ms: 0,
                reason: None,
                error: Some(e.to_string()),
            }),
        }
    }
    let total = crate::db::count_entities(pool).await;
    info!("[{}] sync complete, total entities: {}", tag, total);
    results
}

/// Force sync all sources (always download and reimport).
pub async fn force_all(
    pool: &Arc<PgPool>,
    js: &async_nats::jetstream::Context,
    config: &Config,
    tag: &str,
) -> Vec<SourceResult> {
    let mut results = Vec::new();
    let all_sources: Vec<(&str, &str, &str)> = SOURCES.iter()
        .chain(
            OPTIONAL_SOURCES.iter().filter(|(_, _, _)| config.opensanctions_enabled)
        )
        .copied()
        .collect();
    for (source, url_key, filename) in &all_sources {
        let url = get_url(config, url_key);
        if url.is_empty() {
            continue;
        }
        let result =
            force_source(pool, js, source, url, filename, &config.data_dir, config.batch_size, tag)
                .await;
        match result {
            Ok(r) => results.push(r),
            Err(e) => results.push(SourceResult {
                source: source.to_string(),
                status: "failed".to_string(),
                trigger_type: tag.to_string(),
                parsed: 0,
                upserted: 0,
                new: 0,
                updated: 0,
                deactivated: 0,
                duration_ms: 0,
                reason: None,
                error: Some(e.to_string()),
            }),
        }
    }
    let total = crate::db::count_entities(pool).await;
    info!("[{}] force sync complete, total entities: {}", tag, total);
    results
}

/// Sync specific source(s) based on request.
/// source_filter: "all", "ofac", "eu", "un", "uk_csl", "us_csl", "non_sdn", "fincen_311", "opensanctions"
/// force: if true, always download and reimport
pub async fn sync_sources(
    pool: &Arc<PgPool>,
    js: &async_nats::jetstream::Context,
    config: &Config,
    source_filter: &str,
    force: bool,
    tag: &str,
) -> Vec<SourceResult> {
    let mut results = Vec::new();
    let all_sources: Vec<(&str, &str, &str)> = SOURCES.iter()
        .chain(
            OPTIONAL_SOURCES.iter().filter(|(_, _, _)| config.opensanctions_enabled)
        )
        .copied()
        .collect();

    for (source, url_key, filename) in &all_sources {
        if source_filter != "all" && source_filter != *source {
            continue;
        }

        let url = get_url(config, url_key);
        if url.is_empty() {
            continue;
        }

        let result = if force {
            force_source(pool, js, source, url, filename, &config.data_dir, config.batch_size, tag)
                .await
        } else {
            ensure_source(pool, js, source, url, filename, &config.data_dir, config.batch_size, tag)
                .await
        };

        match result {
            Ok(r) => results.push(r),
            Err(e) => results.push(SourceResult {
                source: source.to_string(),
                status: "failed".to_string(),
                trigger_type: tag.to_string(),
                parsed: 0,
                upserted: 0,
                new: 0,
                updated: 0,
                deactivated: 0,
                duration_ms: 0,
                reason: None,
                error: Some(e.to_string()),
            }),
        }
    }

    results
}
