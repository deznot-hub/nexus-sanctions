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
use async_nats::jetstream;
use futures_util::StreamExt;
use sqlx::PgPool;
use std::sync::Arc;
use tracing::{error, info, warn};

use crate::audit::save_screening_log;
use crate::contracts::{
    ImportStatusEvent, ScreenRequest, ScreenResponse, SUBJECT_IMPORT_STATUS,
    SUBJECT_SCREEN_REPLY_PREFIX, SUBJECT_SCREEN_REQUEST,
};
use crate::screening::screen;
use crate::search::index::SharedSearchEngine;

pub async fn start_screening_consumer(
    pool: Arc<PgPool>,
    js: jetstream::Context,
    nats: async_nats::Client,
    max_screen_results: i64,
    search_engine: SharedSearchEngine,
) -> Result<()> {
    let stream = js.get_stream("COMPLIANCE").await?;
    let consumer = stream
        .get_or_create_consumer(
            "sanctions-screener",
            jetstream::consumer::pull::Config {
                durable_name: Some("sanctions-screener".into()),
                filter_subject: SUBJECT_SCREEN_REQUEST.into(),
                ack_policy: jetstream::consumer::AckPolicy::Explicit,
                max_deliver: 3,
                ack_wait: std::time::Duration::from_secs(10),
                max_ack_pending: 50,
                ..Default::default()
            },
        )
        .await?;

    info!("NATS screening consumer ready on {}", SUBJECT_SCREEN_REQUEST);

    loop {
        let mut messages = match consumer.messages().await {
            Ok(m) => m,
            Err(e) => {
                error!("Screening consumer stream error: {}", e);
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                continue;
            }
        };

        while let Some(Ok(msg)) = messages.next().await {
            let payload = msg.payload.clone();
            let subject = msg.subject.clone();

            // Parse request
            let req: ScreenRequest = match serde_json::from_slice(&payload) {
                Ok(r) => r,
                Err(e) => {
                    error!("Failed to parse screening request on {}: {}", subject, e);
                    let _ = msg.ack().await;
                    continue;
                }
            };

            info!(
                "[screen] request_id={} type={} query='{}'",
                req.request_id, req.screen_type, req.query_text
            );

            // Run screening
            let response = match screen(&search_engine, &pool, &req, max_screen_results).await {
                Ok(resp) => resp,
                Err(e) => {
                    error!("Screening error for {}: {}", req.request_id, e);
                    ScreenResponse {
                        request_id: req.request_id.clone(),
                        status: "error".into(),
                        match_count: 0,
                        best_score: 0.0,
                        matches: vec![],
                        response_time_ms: 0,
                        error: Some(e.to_string()),
                    }
                }
            };

            // Save audit log
            if let Err(e) = save_screening_log(&pool, &req, &response).await {
                warn!("Failed to save screening log for {}: {}", req.request_id, e);
            }

            // Publish reply via core NATS (not JetStream) so Go subscriber receives it
            let reply_subject = format!("{}{}", SUBJECT_SCREEN_REPLY_PREFIX, req.request_id);
            let reply_bytes = serde_json::to_vec(&response).unwrap_or_default();
            if let Err(e) = nats.publish(reply_subject.clone(), reply_bytes.into()).await {
                error!("Failed to publish reply to {}: {}", reply_subject, e);
            }

            // Ack the message
            if let Err(e) = msg.ack().await {
                error!("Failed to ack screening message: {}", e);
            }
        }
    }
}

/// Publish an import status event to NATS.
pub async fn publish_import_status(
    js: &jetstream::Context,
    event: &ImportStatusEvent,
) -> Result<()> {
    let bytes = serde_json::to_vec(event)?;
    js.publish(SUBJECT_IMPORT_STATUS, bytes.into()).await?;
    Ok(())
}
