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

use std::env;

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct Config {
    pub database_url: String,
    pub nats_url: String,
    pub log_level: String,
    pub fetch_interval_hours: u64,
    pub screen_timeout_ms: u64,
    pub default_threshold: f64,
    pub batch_size: usize,
    pub max_screen_results: i64,
    // Primary government sources (public domain)
    pub ofac_xml_url: String,
    pub eu_xml_url: String,
    pub un_xml_url: String,
    pub uk_csl_url: String,
    pub us_csl_url: String,
    pub non_sdn_xml_url: String,
    pub fincen_311_url: String,
    // OpenSanctions (BYOK — commercial, disabled by default)
    pub opensanctions_url: String,
    pub opensanctions_api_key: String,
    pub opensanctions_enabled: bool,
    // Embeddings (OpenAI-compatible API) for cross-script matching
    pub embeddings_base_url: String,
    pub embeddings_model: String,
    pub embeddings_api_key: String,
    pub embeddings_enabled: bool,
    pub data_dir: String,
}

impl Config {
    pub fn from_env() -> Self {
        Self {
            database_url: env::var("DATABASE_URL")
                .unwrap_or_else(|_| "postgres://admin:password@localhost:5432/sanctions_hub".into()),
            nats_url: env::var("NATS_URL")
                .unwrap_or_else(|_| "nats://localhost:4222".into()),
            log_level: env::var("RUST_LOG")
                .unwrap_or_else(|_| "info".into()),
            fetch_interval_hours: env::var("SANCTIONS_FETCH_INTERVAL_HOURS")
                .unwrap_or_else(|_| "24".into())
                .parse()
                .unwrap_or(24),
            screen_timeout_ms: env::var("SANCTIONS_SCREEN_TIMEOUT_MS")
                .unwrap_or_else(|_| "500".into())
                .parse()
                .unwrap_or(500),
            default_threshold: env::var("SANCTIONS_DEFAULT_THRESHOLD")
                .unwrap_or_else(|_| "75.0".into())
                .parse()
                .unwrap_or(75.0),
            batch_size: env::var("SANCTIONS_BATCH_SIZE")
                .unwrap_or_else(|_| "5000".into())
                .parse()
                .unwrap_or(5000),
            max_screen_results: env::var("SANCTIONS_MAX_SCREEN_RESULTS")
                .unwrap_or_else(|_| "10".into())
                .parse()
                .unwrap_or(10),
            ofac_xml_url: env::var("OFAC_XML_URL")
                .unwrap_or_else(|_| "https://sanctionslistservice.ofac.treas.gov/api/PublicationPreview/exports/SDN_ADVANCED.XML".into()),
            eu_xml_url: env::var("EU_XML_URL")
                .unwrap_or_else(|_| "https://webgate.ec.europa.eu/fsd/fsf/public/files/xmlFullSanctionsList_1_1/content?token=dG9rZW4tMjAxNw".into()),
            un_xml_url: env::var("UN_XML_URL")
                .unwrap_or_else(|_| "https://scsanctions.un.org/resources/xml/en/consolidated.xml".into()),
            uk_csl_url: env::var("UK_CSL_URL")
                .unwrap_or_else(|_| "https://sanctionslist.fcdo.gov.uk/docs/UK-Sanctions-List.xml".into()),
            us_csl_url: env::var("US_CSL_URL")
                .unwrap_or_else(|_| "https://data.trade.gov/downloadable_consolidated_screening_list/v1/consolidated.csv".into()),
            non_sdn_xml_url: env::var("NON_SDN_XML_URL")
                .unwrap_or_else(|_| "https://sanctionslistservice.ofac.treas.gov/api/PublicationPreview/exports/CONS_ADVANCED.XML".into()),
            fincen_311_url: env::var("FINCEN_311_URL")
                .unwrap_or_else(|_| "https://data.opensanctions.org/datasets/latest/us_fincen_special_measures/index.json".into()),
            opensanctions_url: env::var("OPENSANCTIONS_URL")
                .unwrap_or_else(|_| "".into()),
            opensanctions_api_key: env::var("OPENSANCTIONS_API_KEY")
                .unwrap_or_else(|_| "".into()),
            opensanctions_enabled: env::var("OPENSANCTIONS_ENABLED")
                .map(|v| v == "true" || v == "1")
                .unwrap_or(false),
            embeddings_base_url: env::var("EMBEDDINGS_BASE_URL")
                .unwrap_or_else(|_| "https://api.openai.com/v1".into()),
            embeddings_model: env::var("EMBEDDINGS_MODEL")
                .unwrap_or_else(|_| "text-embedding-3-small".into()),
            embeddings_api_key: env::var("EMBEDDINGS_API_KEY")
                .unwrap_or_default(),
            embeddings_enabled: env::var("EMBEDDINGS_ENABLED")
                .map(|v| v == "true" || v == "1")
                .unwrap_or(false),
            data_dir: env::var("SANCTIONS_DATA_DIR")
                .unwrap_or_else(|_| "/data/sanctions".into()),
        }
    }
}
