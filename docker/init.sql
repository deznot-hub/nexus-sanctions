-- ═══════════════════════════════════════════════════════════════
-- nexus-sanctions: Database Schema Initialization
-- Consolidated migration script for standalone deployment
-- ═══════════════════════════════════════════════════════════════

-- Extensions
CREATE EXTENSION IF NOT EXISTS pg_trgm;
CREATE EXTENSION IF NOT EXISTS fuzzystrmatch;
CREATE EXTENSION IF NOT EXISTS pgcrypto;

-- Schema
CREATE SCHEMA IF NOT EXISTS sanctions;

-- ─── san_entities: main sanctions table ───────────────────────
CREATE TABLE IF NOT EXISTS sanctions.san_entities (
    id               UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    source           TEXT NOT NULL CHECK (source IN ('ofac', 'eu', 'un', 'uk_csl', 'us_csl', 'non_sdn', 'fincen_311', 'opensanctions')),
    external_id      TEXT NOT NULL,
    entity_type      TEXT NOT NULL CHECK (entity_type IN ('individual', 'entity', 'vessel', 'aircraft')),
    primary_name     TEXT NOT NULL,
    first_name       TEXT,
    last_name        TEXT,
    title            TEXT,
    designation      TEXT,
    gender           TEXT,
    listed_on        DATE,
    last_updated     DATE,
    comments         TEXT,
    reference_number TEXT,
    program          TEXT,
    raw_data         JSONB,
    is_active        BOOLEAN NOT NULL DEFAULT true,
    created_at       TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at       TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (source, external_id)
);

-- ─── san_aliases: alternative names ───────────────────────────
CREATE TABLE IF NOT EXISTS sanctions.san_aliases (
    id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    entity_id   UUID NOT NULL REFERENCES sanctions.san_entities(id) ON DELETE CASCADE,
    alias_name  TEXT NOT NULL,
    alias_type  TEXT,
    quality     TEXT,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- ─── san_documents: passports, IDs, registration numbers ──────
CREATE TABLE IF NOT EXISTS sanctions.san_documents (
    id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    entity_id   UUID NOT NULL REFERENCES sanctions.san_entities(id) ON DELETE CASCADE,
    doc_type    TEXT,
    doc_number  TEXT,
    country     TEXT,
    issue_date  DATE,
    expiry_date DATE,
    raw_data    JSONB,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- ─── san_addresses: addresses of sanctioned entities ──────────
CREATE TABLE IF NOT EXISTS sanctions.san_addresses (
    id           UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    entity_id    UUID NOT NULL REFERENCES sanctions.san_entities(id) ON DELETE CASCADE,
    country      TEXT,
    city         TEXT,
    state        TEXT,
    zip_code     TEXT,
    address_line TEXT,
    raw_data     JSONB,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- ─── san_nationalities: citizenships ──────────────────────────
CREATE TABLE IF NOT EXISTS sanctions.san_nationalities (
    id           UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    entity_id    UUID NOT NULL REFERENCES sanctions.san_entities(id) ON DELETE CASCADE,
    country      TEXT NOT NULL,
    country_iso2 TEXT,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- ─── san_birth_dates: dates of birth ──────────────────────────
CREATE TABLE IF NOT EXISTS sanctions.san_birth_dates (
    id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    entity_id   UUID NOT NULL REFERENCES sanctions.san_entities(id) ON DELETE CASCADE,
    birth_date  DATE,
    birth_year  INT,
    birth_place TEXT,
    country     TEXT,
    is_circa    BOOLEAN DEFAULT false,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- ─── san_import_runs: ETL import journal ──────────────────────
CREATE TABLE IF NOT EXISTS sanctions.san_import_runs (
    id                  UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    source              TEXT NOT NULL CHECK (source IN ('ofac', 'eu', 'un', 'uk_csl', 'us_csl', 'non_sdn', 'fincen_311', 'opensanctions')),
    file_url            TEXT,
    file_size_bytes     BIGINT,
    trigger_type        TEXT NOT NULL DEFAULT 'startup' CHECK (trigger_type IN ('startup', 'cron', 'manual')),
    entities_parsed     INT NOT NULL DEFAULT 0,
    entities_upserted   INT NOT NULL DEFAULT 0,
    entities_new        INT NOT NULL DEFAULT 0,
    entities_updated    INT NOT NULL DEFAULT 0,
    entities_deactivated INT NOT NULL DEFAULT 0,
    status              TEXT NOT NULL DEFAULT 'running' CHECK (status IN ('running', 'completed', 'failed')),
    error_message       TEXT,
    started_at          TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    completed_at        TIMESTAMPTZ
);

-- ─── san_screening_log: audit trail for screening requests ─────
CREATE TABLE IF NOT EXISTS sanctions.san_screening_log (
    id                UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    request_id        TEXT NOT NULL,
    org_id            UUID,
    user_id           UUID,
    screen_type       TEXT NOT NULL DEFAULT 'api',
    query_text        TEXT NOT NULL,
    query_metadata    JSONB,
    match_status      TEXT NOT NULL DEFAULT 'clear' CHECK (match_status IN ('clear', 'potential_match', 'confirmed_match', 'error')),
    match_count       INT NOT NULL DEFAULT 0,
    best_match_score  DOUBLE PRECISION,
    matches_payload   JSONB,
    match_details     JSONB,
    response_time_ms  INT,
    query_normalized  TEXT,
    query_country     TEXT,
    query_address     TEXT,
    index_version     TEXT,
    search_engine_version TEXT,
    created_at        TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- ─── san_crypto_addresses ─────────────────────────────────────
CREATE TABLE IF NOT EXISTS sanctions.san_crypto_addresses (
    id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    entity_id   UUID NOT NULL REFERENCES sanctions.san_entities(id) ON DELETE CASCADE,
    currency    TEXT NOT NULL,
    address     TEXT NOT NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- ─── san_affiliations ─────────────────────────────────────────
CREATE TABLE IF NOT EXISTS sanctions.san_affiliations (
    id                  UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    entity_id           UUID NOT NULL REFERENCES sanctions.san_entities(id) ON DELETE CASCADE,
    affiliated_name     TEXT,
    relationship        TEXT,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- ─── san_historical_info ──────────────────────────────────────
CREATE TABLE IF NOT EXISTS sanctions.san_historical_info (
    id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    entity_id   UUID NOT NULL REFERENCES sanctions.san_entities(id) ON DELETE CASCADE,
    info_type   TEXT,
    value       TEXT,
    from_date   DATE,
    to_date     DATE,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- ─── san_search_tuning ────────────────────────────────────────
CREATE TABLE IF NOT EXISTS sanctions.san_search_tuning (
    id           TEXT PRIMARY KEY DEFAULT 'default',
    config_value JSONB NOT NULL,
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

INSERT INTO sanctions.san_search_tuning (id, config_value)
VALUES ('default', '{"threshold": 75.0, "weight_name": 35.0, "weight_address": 25.0, "weight_id": 50.0, "weight_supporting": 15.0, "tfidf_enabled": false, "embeddings_enabled": false, "embeddings_cross_script_only": true, "embeddings_similarity_threshold": 0.7}'::jsonb)
ON CONFLICT (id) DO NOTHING;

-- ─── Indexes ──────────────────────────────────────────────────

-- GIN trigram indexes for fuzzy search
CREATE INDEX IF NOT EXISTS idx_san_entities_primary_name_trgm
    ON sanctions.san_entities USING GIN (primary_name gin_trgm_ops);
CREATE INDEX IF NOT EXISTS idx_san_entities_first_name_trgm
    ON sanctions.san_entities USING GIN (first_name gin_trgm_ops);
CREATE INDEX IF NOT EXISTS idx_san_entities_last_name_trgm
    ON sanctions.san_entities USING GIN (last_name gin_trgm_ops);
CREATE INDEX IF NOT EXISTS idx_san_aliases_alias_trgm
    ON sanctions.san_aliases USING GIN (alias_name gin_trgm_ops);

-- B-tree indexes for exact match
CREATE INDEX IF NOT EXISTS idx_san_entities_primary_name_bt
    ON sanctions.san_entities (lower(primary_name));
CREATE INDEX IF NOT EXISTS idx_san_aliases_alias_name_bt
    ON sanctions.san_aliases (lower(alias_name));

-- Supporting indexes
CREATE INDEX IF NOT EXISTS idx_san_entities_source
    ON sanctions.san_entities (source);
CREATE INDEX IF NOT EXISTS idx_san_entities_source_ext
    ON sanctions.san_entities (source, external_id);
CREATE INDEX IF NOT EXISTS idx_san_entities_type
    ON sanctions.san_entities (entity_type);
CREATE INDEX IF NOT EXISTS idx_san_entities_active
    ON sanctions.san_entities (is_active) WHERE is_active = true;
CREATE INDEX IF NOT EXISTS idx_san_entities_program
    ON sanctions.san_entities (program);

CREATE INDEX IF NOT EXISTS idx_san_aliases_entity
    ON sanctions.san_aliases (entity_id);

CREATE INDEX IF NOT EXISTS idx_san_documents_number
    ON sanctions.san_documents (doc_number);
CREATE INDEX IF NOT EXISTS idx_san_documents_entity
    ON sanctions.san_documents (entity_id);

CREATE INDEX IF NOT EXISTS idx_san_import_runs_source
    ON sanctions.san_import_runs (source, started_at DESC);

CREATE INDEX IF NOT EXISTS idx_screening_log_status_score
    ON sanctions.san_screening_log (match_status, best_match_score DESC);
CREATE INDEX IF NOT EXISTS idx_screening_log_created_at
    ON sanctions.san_screening_log (created_at DESC);
CREATE INDEX IF NOT EXISTS idx_screening_log_org_date
    ON sanctions.san_screening_log (org_id, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_screening_log_query_text
    ON sanctions.san_screening_log USING gin (to_tsvector('simple', query_text));

CREATE INDEX IF NOT EXISTS idx_san_crypto_address
    ON sanctions.san_crypto_addresses (address);
CREATE INDEX IF NOT EXISTS idx_san_crypto_entity
    ON sanctions.san_crypto_addresses (entity_id);

CREATE INDEX IF NOT EXISTS idx_san_affiliations_entity
    ON sanctions.san_affiliations (entity_id);

CREATE INDEX IF NOT EXISTS idx_san_historical_entity
    ON sanctions.san_historical_info (entity_id);
CREATE INDEX IF NOT EXISTS idx_san_historical_type
    ON sanctions.san_historical_info (info_type);
