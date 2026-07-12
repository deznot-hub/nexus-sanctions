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

mod audit;
mod config;
mod contracts;
mod db;
mod etl;
mod fetcher;
mod import;
mod loader;
mod nats_handler;
mod normalizer;
mod parsers;
mod screening;
mod search;

use anyhow::Result;
use std::sync::Arc;
use tracing::{error, info};

#[tokio::main]
async fn main() -> Result<()> {
    let config = config::Config::from_env();
    tracing_subscriber::fmt()
        .with_env_filter(&config.log_level)
        .init();

    info!("Starting nexus-sanctions service v0.1.0");

    // ─── Database ──────────────────────────────────────────────
    let pool = db::create_pool(&config.database_url).await?;
    let pool = Arc::new(pool);

    let entity_count = db::count_entities(&pool).await;
    let last_import = db::last_import_time(&pool).await;
    info!("DB ready: {} active entities, last import: {:?}", entity_count, last_import);

    // ─── Search Engine (empty placeholder, built in background) ──
    let search_engine: search::index::SharedSearchEngine =
        Arc::new(tokio::sync::RwLock::new(search::index::SearchEngine::empty()));
    info!("[search-engine] initialized empty, will build in background");

    // ─── NATS ──────────────────────────────────────────────────
    info!("Connecting to NATS at {}...", config.nats_url);
    let nats_client = async_nats::connect(&config.nats_url).await?;
    info!("NATS connected, creating JetStream context...");
    let nats_for_replies = nats_client.clone();
    let js = async_nats::jetstream::new(nats_client);

    // Ensure COMPLIANCE stream exists
    info!("Creating JetStream stream {}...", contracts::STREAM_COMPLIANCE);
    let stream_config = async_nats::jetstream::stream::Config {
        name: contracts::STREAM_COMPLIANCE.to_string(),
        subjects: vec!["compliance.>".to_string()],
        retention: async_nats::jetstream::stream::RetentionPolicy::WorkQueue,
        max_age: std::time::Duration::from_secs(86400),
        ..Default::default()
    };
    let _stream = js.get_or_create_stream(stream_config).await?;
    info!("JetStream stream {} ready", contracts::STREAM_COMPLIANCE);

    // ─── HTTP server (REST API + health) ──────────────────────
    let import_pool = pool.clone();
    let import_js = js.clone();
    let import_config = config.clone();
    let health_pool = pool.clone();
    let health_engine = search_engine.clone();
    let screen_pool = pool.clone();
    let screen_engine = search_engine.clone();
    let screen_max = config.max_screen_results;
    let search_engine_http = search_engine.clone();
    let stats_pool = pool.clone();
    let entity_pool = pool.clone();
    let port = std::env::var("PORT").unwrap_or_else(|_| "9091".to_string());
    let app = axum::Router::new()
        // ─── Health ───────────────────────────────────────────
        .route(
            "/health",
            axum::routing::get(move || {
                let p = health_pool.clone();
                let e = health_engine.clone();
                async move {
                    let count = db::count_entities(&p).await;
                    let last = db::last_import_time(&p).await;
                    let engine = e.read().await;
                    axum::Json(serde_json::json!({
                        "status": "ok",
                        "entities_count": count,
                        "last_import": last,
                        "search_engine": {
                            "indexed_entities": engine.len(),
                            "version": engine.version(),
                        },
                    }))
                }
            }),
        )
        // ─── POST /api/v1/sanctions/import — manual ETL trigger ──
        .route(
            "/api/v1/sanctions/import",
            axum::routing::post(move |axum::Json(body): axum::Json<serde_json::Value>| {
                let pool = import_pool.clone();
                let js = import_js.clone();
                let config = import_config.clone();
                async move {
                    let source_filter = body
                        .get("source")
                        .and_then(|v| v.as_str())
                        .unwrap_or("all");
                    let force = body.get("force").and_then(|v| v.as_bool()).unwrap_or(false);

                    let results = import::sync_sources(
                        &pool,
                        &js,
                        &config,
                        source_filter,
                        force,
                        "manual",
                    )
                    .await;

                    let total = db::count_entities(&pool).await;
                    axum::Json(serde_json::json!({
                        "results": results,
                        "total_entities": total,
                    }))
                }
            }),
        )
        // ─── POST /api/v1/sanctions/screen — direct screening via HTTP ──
        .route(
            "/api/v1/sanctions/screen",
            axum::routing::post(move |axum::Json(body): axum::Json<serde_json::Value>| {
                let pool = screen_pool.clone();
                let engine = screen_engine.clone();
                let max = screen_max;
                async move {
                    let request_id = body
                        .get("request_id")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| {
                            format!("http-{}", chrono::Utc::now().timestamp_millis())
                        });
                    let query_text = body
                        .get("query_text")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let query_type = body
                        .get("query_type")
                        .and_then(|v| v.as_str())
                        .unwrap_or("individual")
                        .to_string();
                    let query_country = body
                        .get("query_country")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string());
                    let query_address = body
                        .get("query_address")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string());
                    let screen_type = body
                        .get("screen_type")
                        .and_then(|v| v.as_str())
                        .unwrap_or("api")
                        .to_string();
                    let threshold = body
                        .get("threshold")
                        .and_then(|v| v.as_f64());
                    let org_id = body
                        .get("org_id")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string());
                    let user_id = body
                        .get("user_id")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string());

                    if query_text.is_empty() {
                        return axum::Json(serde_json::json!({
                            "request_id": request_id,
                            "status": "error",
                            "error": "query_text is required",
                        }));
                    }

                    let req = contracts::ScreenRequest {
                        request_id: request_id.clone(),
                        screen_type,
                        query_text,
                        query_type,
                        query_country,
                        query_address,
                        metadata: None,
                        org_id,
                        user_id,
                        threshold,
                    };

                    match screening::screen(&engine, &pool, &req, max).await {
                        Ok(resp) => axum::Json(serde_json::to_value(&resp).unwrap_or_default()),
                        Err(e) => axum::Json(serde_json::json!({
                            "request_id": request_id,
                            "status": "error",
                            "error": e.to_string(),
                        })),
                    }
                }
            }),
        )
        // ─── GET /api/v1/sanctions/search — quick search (no audit log) ──
        .route(
            "/api/v1/sanctions/search",
            axum::routing::get(move |axum::extract::Query(params): axum::extract::Query<serde_json::Value>| {
                let engine = search_engine_http.clone();
                async move {
                    let query = params
                        .get("q")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let threshold = params
                        .get("threshold")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(50.0);
                    let limit = params
                        .get("limit")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(10) as usize;

                    if query.is_empty() {
                        return axum::Json(serde_json::json!({
                            "status": "error",
                            "error": "query parameter 'q' is required",
                        }));
                    }

                    let search_engine = engine.read().await;
                    let results = search_engine.search_async(
                        query,
                        "individual",
                        None,
                        threshold,
                        limit,
                    ).await;

                    let matches: Vec<serde_json::Value> = results.iter()
                        .map(|r| serde_json::to_value(r.to_screen_match()).unwrap_or_default())
                        .collect();

                    axum::Json(serde_json::json!({
                        "status": "ok",
                        "query": query,
                        "match_count": matches.len(),
                        "matches": matches,
                    }))
                }
            }),
        )
        // ─── GET /api/v1/sanctions/stats — index statistics ──
        .route(
            "/api/v1/sanctions/stats",
            axum::routing::get(move || {
                let pool = stats_pool.clone();
                async move {
                    let total = db::count_entities(&pool).await;
                    let last_import = db::last_import_time(&pool).await;

                    // Count by source
                    let source_counts: Vec<(String, i64)> = sqlx::query_as(
                        "SELECT source, COUNT(*) FROM sanctions.san_entities WHERE is_active = true GROUP BY source ORDER BY source",
                    )
                    .fetch_all(&*pool)
                    .await
                    .unwrap_or_default();

                    let sources: Vec<serde_json::Value> = source_counts.iter()
                        .map(|(s, c)| serde_json::json!({"source": s, "count": c}))
                        .collect();

                    axum::Json(serde_json::json!({
                        "status": "ok",
                        "total_entities": total,
                        "last_import": last_import,
                        "sources": sources,
                    }))
                }
            }),
        )
        // ─── GET /api/v1/sanctions/entity/:id — entity details ──
        .route(
            "/api/v1/sanctions/entity/{id}",
            axum::routing::get(move |axum::extract::Path(id): axum::extract::Path<String>| {
                let pool = entity_pool.clone();
                async move {
                    let entity: Option<(uuid::Uuid, String, String, String, String, Option<String>, Option<String>, Option<String>, bool, serde_json::Value)> = sqlx::query_as(
                        r#"SELECT id, source, external_id, entity_type, primary_name,
                                  program, reference_number, comments, is_active, raw_data
                           FROM sanctions.san_entities WHERE id = $1"#,
                    )
                    .bind(uuid::Uuid::parse_str(&id).ok())
                    .fetch_optional(&*pool)
                    .await
                    .ok()
                    .flatten();

                    match entity {
                        Some((eid, source, ext_id, etype, name, program, ref_num, comments, is_active, raw)) => {
                            // Fetch aliases
                            let aliases: Vec<(String, Option<String>)> = sqlx::query_as(
                                "SELECT alias_name, alias_type FROM sanctions.san_aliases WHERE entity_id = $1",
                            )
                            .bind(eid)
                            .fetch_all(&*pool)
                            .await
                            .unwrap_or_default();

                            // Fetch addresses
                            let addresses: Vec<(Option<String>, Option<String>, Option<String>)> = sqlx::query_as(
                                r#"SELECT country, city, address_line FROM sanctions.san_addresses WHERE entity_id = $1"#,
                            )
                            .bind(eid)
                            .fetch_all(&*pool)
                            .await
                            .unwrap_or_default();

                            let alias_list: Vec<serde_json::Value> = aliases.iter()
                                .map(|(n, t)| serde_json::json!({"name": n, "type": t}))
                                .collect();

                            let addr_list: Vec<serde_json::Value> = addresses.iter()
                                .map(|(c, ci, a)| serde_json::json!({
                                    "country": c,
                                    "city": ci,
                                    "address_line": a,
                                }))
                                .collect();

                            axum::Json(serde_json::json!({
                                "status": "ok",
                                "entity": {
                                    "id": eid.to_string(),
                                    "source": source,
                                    "external_id": ext_id,
                                    "entity_type": etype,
                                    "primary_name": name,
                                    "program": program,
                                    "reference_number": ref_num,
                                    "comments": comments,
                                    "is_active": is_active,
                                    "aliases": alias_list,
                                    "addresses": addr_list,
                                    "raw_data": raw,
                                },
                            }))
                        }
                        None => axum::Json(serde_json::json!({
                            "status": "error",
                            "error": "entity not found",
                        })),
                    }
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind(format!("0.0.0.0:{}", port)).await?;
    info!("nexus-sanctions HTTP server listening on 0.0.0.0:{}", port);

    tokio::spawn(async move {
        if let Err(e) = axum::serve(listener, app).await {
            error!("HTTP server error: {}", e);
        }
    });

    // ─── Build search index in background ────────────────────
    let bg_pool = pool.clone();
    let bg_engine = search_engine.clone();
    tokio::spawn(async move {
        info!("[search-engine] building index in background...");
        rebuild_index(&bg_pool, &bg_engine).await;
    });

    // ─── Sync on startup (soft mode: skip sources with data) ──
    info!("[startup] syncing sanctions sources...");
    let startup_pool = pool.clone();
    let startup_js = js.clone();
    let startup_config = config.clone();
    let startup_engine = search_engine.clone();
    tokio::spawn(async move {
        import::sync_all(&startup_pool, &startup_js, &startup_config, "startup").await;
        // Rebuild search index after startup import
        rebuild_index(&startup_pool, &startup_engine).await;
    });

    // ─── Scheduled sync (force mode: always re-download) ──────
    let cron_pool = pool.clone();
    let cron_js = js.clone();
    let cron_config = config.clone();
    let cron_engine = search_engine.clone();
    tokio::spawn(async move {
        let interval =
            std::time::Duration::from_secs(cron_config.fetch_interval_hours * 3600);
        loop {
            info!("[cron] next sync in {} hours", cron_config.fetch_interval_hours);
            tokio::time::sleep(interval).await;
            info!("[cron] starting scheduled force sync");
            import::force_all(&cron_pool, &cron_js, &cron_config, "cron").await;
            // Rebuild search index after cron import
            rebuild_index(&cron_pool, &cron_engine).await;
        }
    });

    // ─── NATS screening consumer ───────────────────────────────
    let screen_pool = pool.clone();
    let screen_js = js.clone();
    nats_handler::start_screening_consumer(
        screen_pool,
        screen_js,
        nats_for_replies,
        config.max_screen_results,
        search_engine.clone(),
    )
    .await?;

    Ok(())
}

/// Rebuild the in-memory search index from PostgreSQL.
async fn rebuild_index(pool: &Arc<sqlx::PgPool>, engine: &search::index::SharedSearchEngine) {
    match search::index::SearchEngine::build_from_db(pool).await {
        Ok(new_engine) => {
            let count = new_engine.len();
            let version = new_engine.version().to_string();
            let mut w = engine.write().await;
            *w = new_engine;
            info!("[search-engine] index rebuilt: {} entities, version: {}", count, version);
        }
        Err(e) => {
            error!("[search-engine] failed to rebuild index: {}", e);
        }
    }
}
