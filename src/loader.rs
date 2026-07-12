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
use tracing::{info, warn};

use crate::normalizer::NormalizedEntity;

/// Load a batch of normalized entities into the database using upsert.
/// Returns (upserted, new_count, updated_count).
pub async fn load_batch(pool: &PgPool, entities: &[NormalizedEntity]) -> Result<(usize, i64, i64)> {
    let mut upserted = 0usize;
    let mut new_count = 0i64;
    let mut updated_count = 0i64;
    for entity in entities {
        let res = upsert_entity(pool, entity).await;
        match res {
            Ok((true, is_new)) => {
                upserted += 1;
                if is_new {
                    new_count += 1;
                } else {
                    updated_count += 1;
                }
            }
            Ok((false, _)) => {} // no rows affected
            Err(e) => warn!("Failed to upsert entity {} {}: {}", entity.source, entity.external_id, e),
        }
    }
    Ok((upserted, new_count, updated_count))
}

/// Upsert a single entity. Returns (success, is_new).
/// is_new = true when a new row was INSERTed (xmax = 0), false when UPDATEd.
async fn upsert_entity(pool: &PgPool, entity: &NormalizedEntity) -> Result<(bool, bool)> {
    // Upsert main entity — xmax = 0 means INSERT (new row), otherwise UPDATE
    let row: Option<(uuid::Uuid, bool)> = sqlx::query_as(
        r#"
        INSERT INTO sanctions.san_entities
            (source, external_id, entity_type, primary_name, first_name, last_name,
             title, designation, gender, listed_on, last_updated, comments,
             reference_number, program, raw_data, is_active, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, true, NOW())
        ON CONFLICT (source, external_id) DO UPDATE SET
            entity_type = EXCLUDED.entity_type,
            primary_name = EXCLUDED.primary_name,
            first_name = EXCLUDED.first_name,
            last_name = EXCLUDED.last_name,
            title = EXCLUDED.title,
            designation = EXCLUDED.designation,
            gender = EXCLUDED.gender,
            listed_on = EXCLUDED.listed_on,
            last_updated = EXCLUDED.last_updated,
            comments = EXCLUDED.comments,
            reference_number = EXCLUDED.reference_number,
            program = EXCLUDED.program,
            raw_data = EXCLUDED.raw_data,
            is_active = true,
            updated_at = NOW()
        RETURNING id, (xmax = 0) AS is_new
        "#,
    )
    .bind(&entity.source)
    .bind(&entity.external_id)
    .bind(&entity.entity_type)
    .bind(&entity.primary_name)
    .bind(&entity.first_name)
    .bind(&entity.last_name)
    .bind(&entity.title)
    .bind(&entity.designation)
    .bind(&entity.gender)
    .bind(entity.listed_on)
    .bind(entity.last_updated)
    .bind(&entity.comments)
    .bind(&entity.reference_number)
    .bind(&entity.program)
    .bind(&entity.raw_data)
    .fetch_optional(pool)
    .await?;

    let (entity_id, is_new) = match row {
        Some((id, new)) => (id, new),
        None => return Ok((false, false)),
    };

    // Replace aliases (delete + insert)
    sqlx::query("DELETE FROM sanctions.san_aliases WHERE entity_id = $1")
        .bind(entity_id)
        .execute(pool)
        .await?;

    for alias in &entity.aliases {
        sqlx::query(
            r#"INSERT INTO sanctions.san_aliases (entity_id, alias_name, alias_type, quality)
               VALUES ($1, $2, $3, $4)"#,
        )
        .bind(entity_id)
        .bind(&alias.alias_name)
        .bind(&alias.alias_type)
        .bind(&alias.quality)
        .execute(pool)
        .await?;
    }

    // Replace documents
    sqlx::query("DELETE FROM sanctions.san_documents WHERE entity_id = $1")
        .bind(entity_id)
        .execute(pool)
        .await?;

    for doc in &entity.documents {
        sqlx::query(
            r#"INSERT INTO sanctions.san_documents (entity_id, doc_type, doc_number, country, raw_data)
               VALUES ($1, $2, $3, $4, $5)"#,
        )
        .bind(entity_id)
        .bind(&doc.doc_type)
        .bind(&doc.doc_number)
        .bind(&doc.country)
        .bind(&doc.raw_data)
        .execute(pool)
        .await?;
    }

    // Replace addresses
    sqlx::query("DELETE FROM sanctions.san_addresses WHERE entity_id = $1")
        .bind(entity_id)
        .execute(pool)
        .await?;

    for addr in &entity.addresses {
        sqlx::query(
            r#"INSERT INTO sanctions.san_addresses (entity_id, country, city, state, zip_code, address_line, raw_data)
               VALUES ($1, $2, $3, $4, $5, $6, $7)"#,
        )
        .bind(entity_id)
        .bind(&addr.country)
        .bind(&addr.city)
        .bind(&addr.state)
        .bind(&addr.zip_code)
        .bind(&addr.address_line)
        .bind(&addr.raw_data)
        .execute(pool)
        .await?;
    }

    // Replace nationalities
    sqlx::query("DELETE FROM sanctions.san_nationalities WHERE entity_id = $1")
        .bind(entity_id)
        .execute(pool)
        .await?;

    for nat in &entity.nationalities {
        sqlx::query(
            r#"INSERT INTO sanctions.san_nationalities (entity_id, country)
               VALUES ($1, $2)"#,
        )
        .bind(entity_id)
        .bind(nat)
        .execute(pool)
        .await?;
    }

    // Replace birth dates
    sqlx::query("DELETE FROM sanctions.san_birth_dates WHERE entity_id = $1")
        .bind(entity_id)
        .execute(pool)
        .await?;

    for bd in &entity.birth_dates {
        sqlx::query(
            r#"INSERT INTO sanctions.san_birth_dates (entity_id, birth_date, birth_year, birth_place, country, is_circa)
               VALUES ($1, $2, $3, $4, $5, $6)"#,
        )
        .bind(entity_id)
        .bind(bd.birth_date)
        .bind(bd.birth_year)
        .bind(&bd.birth_place)
        .bind(&bd.country)
        .bind(bd.is_circa)
        .execute(pool)
        .await?;
    }

    Ok((true, is_new))
}

/// Deactivate entities from a given source that were not updated in this import run.
pub async fn deactivate_stale(pool: &PgPool, source: &str, import_started: chrono::DateTime<chrono::Utc>) -> Result<i64> {
    let result = sqlx::query(
        r#"UPDATE sanctions.san_entities
           SET is_active = false
           WHERE source = $1 AND is_active = true AND updated_at < $2"#,
    )
    .bind(source)
    .bind(import_started)
    .execute(pool)
    .await?;

    Ok(result.rows_affected() as i64)
}

/// Create an import run record.
pub async fn create_import_run(pool: &PgPool, source: &str, file_url: &str, file_size: Option<i64>, trigger_type: &str) -> Result<uuid::Uuid> {
    let row: (uuid::Uuid,) = sqlx::query_as(
        r#"INSERT INTO sanctions.san_import_runs (source, file_url, file_size_bytes, trigger_type, status, started_at)
           VALUES ($1, $2, $3, $4, 'running', NOW()) RETURNING id"#,
    )
    .bind(source)
    .bind(file_url)
    .bind(file_size)
    .bind(trigger_type)
    .fetch_one(pool)
    .await?;
    Ok(row.0)
}

/// Complete an import run record.
pub async fn complete_import_run(
    pool: &PgPool,
    run_id: uuid::Uuid,
    parsed: i64,
    upserted: i64,
    new_count: i64,
    updated_count: i64,
    deactivated: i64,
    status: &str,
    error: Option<&str>,
) -> Result<()> {
    sqlx::query(
        r#"UPDATE sanctions.san_import_runs
           SET entities_parsed = $2, entities_upserted = $3, entities_new = $4, entities_updated = $5,
               entities_deactivated = $6, status = $7, error_message = $8, completed_at = NOW()
           WHERE id = $1"#,
    )
    .bind(run_id)
    .bind(parsed)
    .bind(upserted)
    .bind(new_count)
    .bind(updated_count)
    .bind(deactivated)
    .bind(status)
    .bind(error)
    .execute(pool)
    .await?;
    info!("Import run {} completed: {} parsed, {} upserted ({} new, {} updated), {} deactivated", run_id, parsed, upserted, new_count, updated_count, deactivated);
    Ok(())
}
