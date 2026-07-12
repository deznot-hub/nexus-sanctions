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
use tracing::info;

/// Run a full ETL import cycle for a given source.
/// Uses mpsc channel to flush batches to DB at batch_size intervals.
pub async fn run_import(
    pool: &PgPool,
    source: &str,
    xml_path: &std::path::Path,
    file_url: &str,
    file_size: Option<i64>,
    batch_size: usize,
    trigger_type: &str,
) -> Result<(i64, i64, i64, i64, i64)> {
    use crate::parsers::get_parser;
    use tokio::sync::mpsc;

    let parser = get_parser(source);
    let import_start = chrono::Utc::now();
    let run_id = crate::loader::create_import_run(pool, source, file_url, file_size, trigger_type).await?;

    info!("[import] starting {} import from {}", source, xml_path.display());

    // Channel: parser (sync callback) → loader (async task)
    let (tx, mut rx) =
        mpsc::unbounded_channel::<crate::normalizer::NormalizedEntity>();

    let pool_clone = pool.clone();
    let batch_size_loader = batch_size;

    // Background loader task: batches entities and flushes to DB
    let loader_handle = tokio::spawn(async move {
        let mut buffer: Vec<crate::normalizer::NormalizedEntity> =
            Vec::with_capacity(batch_size_loader);
        let mut total_upserted: i64 = 0;
        let mut total_new: i64 = 0;
        let mut total_updated: i64 = 0;

        while let Some(entity) = rx.recv().await {
            buffer.push(entity);
            if buffer.len() >= batch_size_loader {
                let (upserted, new, updated) = crate::loader::load_batch(&pool_clone, &buffer)
                    .await
                    .unwrap_or((0, 0, 0));
                total_upserted += upserted as i64;
                total_new += new;
                total_updated += updated;
                info!("[import] flushed batch: {} entities", buffer.len());
                buffer.clear();
            }
        }

        // Flush remaining
        if !buffer.is_empty() {
            let (upserted, new, updated) = crate::loader::load_batch(&pool_clone, &buffer)
                .await
                .unwrap_or((0, 0, 0));
            total_upserted += upserted as i64;
            total_new += new;
            total_updated += updated;
            info!("[import] flushed final batch: {} entities", buffer.len());
        }

        Ok::<(i64, i64, i64), anyhow::Error>((total_upserted, total_new, total_updated))
    });

    // Parse XML — sync callback sends entities through channel
    let mut callback = move |entity: crate::normalizer::NormalizedEntity| -> Result<()> {
        tx.send(entity)
            .map_err(|_| anyhow::anyhow!("loader channel closed"))
    };

    let result = parser.parse_file(xml_path, &mut callback).await;

    match result {
        Ok(total_parsed) => {
            let total_parsed = total_parsed as i64;
            // Close channel so loader task can finish
            drop(callback);
            let (total_upserted, total_new, total_updated) = loader_handle.await??;

            let deactivated =
                crate::loader::deactivate_stale(pool, source, import_start).await?;
            crate::loader::complete_import_run(
                pool,
                run_id,
                total_parsed,
                total_upserted,
                total_new,
                total_updated,
                deactivated,
                "completed",
                None,
            )
            .await?;
            info!(
                "[import] {} complete: {} parsed, {} upserted ({} new, {} updated), {} deactivated",
                source, total_parsed, total_upserted, total_new, total_updated, deactivated
            );
            Ok((total_parsed, total_upserted, total_new, total_updated, deactivated))
        }
        Err(e) => {
            // Close channel so loader task can exit
            drop(callback);
            let _ = loader_handle.await;
            crate::loader::complete_import_run(
                pool,
                run_id,
                0,
                0,
                0,
                0,
                0,
                "failed",
                Some(&e.to_string()),
            )
            .await?;
            Err(e)
        }
    }
}
