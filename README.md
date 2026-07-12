# nexus-sanctions

**Enterprise-grade sanctions screening engine** built in Rust. Downloads, parses, and indexes global sanctions lists from official government sources, providing fast fuzzy name matching with explainable scoring.

## Features

- **7 sanctions data sources** (OFAC, EU, UN, UK CSL, US CSL, Non-SDN, FinCEN 311)
- **In-memory search engine** with Jaro-Winkler fuzzy matching — sub-millisecond screening
- **Explainable scoring** — every match includes a detailed breakdown (name score, ID score, address score, penalties)
- **Cross-script matching** — finds Cyrillic, Arabic, and CJK names via Latin aliases
- **Automatic ETL** — downloads and imports sanctions data on startup, then syncs on a configurable schedule
- **NATS JetStream integration** — async screening via message queue for microservice architectures
- **REST API** — HTTP endpoints for screening, search, stats, and manual imports
- **PostgreSQL + PgBouncer** — isolated `sanctions` schema with connection pooling
- **Docker-ready** — one command to spin up the entire stack

## Quick Start

```bash
# Clone the repository
git clone https://github.com/deznot-hub/nexus-sanctions.git
cd nexus-sanctions

# Copy environment config
cp .env.example .env

# Start the entire stack
docker compose up -d

# Wait for initial data import (~2-5 minutes for first run)
docker logs -f nexus_sanctions
```

Once running, the API is available at `http://localhost:9091`.

## API Endpoints

| Method | Path | Description |
|--------|------|-------------|
| `GET` | `/health` | Health check + index status |
| `GET` | `/api/v1/sanctions/stats` | Entity counts per data source |
| `GET` | `/api/v1/sanctions/search?q=...` | Quick name search (no audit log) |
| `POST` | `/api/v1/sanctions/screen` | Full screening with audit trail |
| `POST` | `/api/v1/sanctions/import` | Manual ETL trigger |
| `GET` | `/api/v1/sanctions/entity/{id}` | Entity details (aliases, addresses) |

### Examples

```bash
# Check stats
curl -s http://localhost:9091/api/v1/sanctions/stats | jq

# Search by name
curl -s "http://localhost:9091/api/v1/sanctions/search?q=Vladimir+Putin&limit=10" | jq

# Full screening (with audit log)
curl -s -X POST http://localhost:9091/api/v1/sanctions/screen \
  -H "Content-Type: application/json" \
  -d '{"query_text":"OSAMA BIN LADEN","query_type":"individual"}' | jq

# Force re-import a specific source
curl -s -X POST http://localhost:9091/api/v1/sanctions/import \
  -H "Content-Type: application/json" \
  -d '{"source":"ofac","force":true}' | jq
```

## Data Sources

| Source | Provider | Format | ~Entities |
|--------|----------|--------|-----------|
| `ofac` | US Treasury (SDN) | XML | ~19,000 |
| `eu` | European Union | XML | ~6,000 |
| `un` | United Nations | XML | ~1,000 |
| `uk_csl` | UK FCDO | XML | ~6,300 |
| `us_csl` | US Trade Dept (Consolidated) | CSV | ~6,700 |
| `non_sdn` | US Treasury (Non-SDN) | XML | ~440 |
| `fincen_311` | FinCEN (via OpenSanctions) | JSON | ~37 |

**Total: ~39,500 unique entities** (SDN duplicates filtered from US CSL)

## Architecture

```
                    ┌──────────────────────────────────┐
                    │         nexus-sanctions          │
                    │       (Rust HTTP + NATS)         │
                    │  In-memory Jaro-Winkler Index    │
                    └──────┬──────────┬────────────────┘
                           │          │
              ┌────────────▼──┐  ┌────▼──────────┐
              │  PgBouncer    │  │  NATS         │
              │  (pooling)    │  │  (JetStream)  │
              └────────┬──────┘  └───────────────┘
                       │
              ┌────────▼──────┐
              │  PostgreSQL   │
              │  sanctions    │
              │  schema       │
              └───────────────┘
```

## Configuration

All settings are controlled via environment variables (see `.env.example`):

| Variable | Default | Description |
|----------|---------|-------------|
| `POSTGRES_PASSWORD` | `changeme` | PostgreSQL password |
| `RUST_LOG` | `info` | Log level (trace/debug/info/warn/error) |
| `SANCTIONS_FETCH_INTERVAL_HOURS` | `24` | Auto-sync interval |
| `SANCTIONS_DEFAULT_THRESHOLD` | `75.0` | Match score threshold (0-100) |
| `SANCTIONS_MAX_SCREEN_RESULTS` | `10` | Max results per screening |
| `DATABASE_URL` | *(set by compose)* | PostgreSQL connection string |
| `NATS_URL` | *(set by compose)* | NATS connection URL |

### Advanced: Search Tuning

The Jaro-Winkler matching algorithm can be tuned via environment variables:

| Variable | Default | Description |
|----------|---------|-------------|
| `UNMATCHED_INDEX_TOKEN_WEIGHT` | `0.05` | Penalty for extra name tokens in index |
| `JARO_WINKLER_BOOST_THRESHOLD` | `0.7` | Jaro-Winkler boost threshold |
| `LENGTH_DIFFERENCE_PENALTY_WEIGHT` | `0.3` | Penalty for name length differences |

## Development

```bash
# Build locally
cargo build --release

# Run with local PostgreSQL + NATS
export DATABASE_URL=postgres://admin:password@localhost:5432/sanctions_hub
export NATS_URL=nats://localhost:4222
cargo run --release
```

## License

[Apache License 2.0](LICENSE) — Copyright 2026 deznot.com
