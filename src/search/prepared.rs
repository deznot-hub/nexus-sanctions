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

use crate::normalizer::normalize_name;
use super::embeddings::{detect_script, Embedding};

/// Pre-computed fields for an indexed entity, used for fast search.
#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct PreparedFields {
    /// Normalized full name (lowercase, no punctuation)
    pub name: String,
    /// Detected script of the primary name
    pub script: &'static str,
    /// Tokenized name terms (e.g. ["nicolas", "maduro"])
    pub name_fields: Vec<String>,
    /// Tokenized alternate names
    pub alt_name_fields: Vec<Vec<String>>,
    /// Tokenized historical names (former names)
    pub historical_name_fields: Vec<HistoricalNameField>,
    /// Prepared addresses
    pub address_fields: Vec<PreparedAddress>,
    /// Prepared government IDs
    pub id_fields: Vec<PreparedID>,
    /// Optional embedding vector for cross-script matching
    pub name_embedding: Option<Embedding>,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct HistoricalNameField {
    pub terms: Vec<String>,
    pub info_type: String,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct PreparedAddress {
    pub country: String,
    pub country_lower: String,
    pub country_code: String,
    pub city: String,
    pub city_lower: String,
    pub city_transliterated: String,
    pub address_line: String,
    pub address_tokens: Vec<String>,
    pub address_transliterated: String,
    pub postal_code: String,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct PreparedID {
    pub id_type: String,
    pub country: String,
    pub identifier: String,
    /// Normalized key for exact matching: type:country:identifier (lowercase)
    pub normalized_key: String,
}

impl PreparedFields {
    /// Build prepared fields from raw entity data.
    pub fn build(
        primary_name: &str,
        alt_names: &[String],
        historical_names: &[(String, String)], // (value, info_type)
        addresses: &[(Option<String>, Option<String>, Option<String>, Option<String>)], // (country, city, address_line, postal)
        government_ids: &[(String, Option<String>, String)], // (type, country, identifier)
    ) -> Self {
        let normalized = normalize_name(primary_name);
        let name_fields = tokenize(&normalized);

        let alt_name_fields = alt_names
            .iter()
            .map(|alt| tokenize(&normalize_name(alt)))
            .collect();

        let historical_name_fields = historical_names
            .iter()
            .map(|(value, info_type)| HistoricalNameField {
                terms: tokenize(&normalize_name(value)),
                info_type: info_type.clone(),
            })
            .collect();

        let address_fields = addresses
            .iter()
            .map(|(country, city, address_line, postal)| {
                let country_str = country.clone().unwrap_or_default();
                let city_str = city.clone().unwrap_or_default();
                let addr_str = address_line.clone().unwrap_or_default();
                PreparedAddress {
                    country_code: super::address::normalize_country(&country_str),
                    country_lower: country_str.to_lowercase(),
                    city_transliterated: super::address::transliterate(&city_str.to_lowercase()),
                    address_transliterated: super::address::transliterate(&addr_str.to_lowercase()),
                    country: country_str,
                    city: city_str.clone(),
                    city_lower: city_str.to_lowercase(),
                    address_line: addr_str.clone(),
                    address_tokens: tokenize(&normalize_name(&addr_str)),
                    postal_code: postal.clone().unwrap_or_default(),
                }
            })
            .collect();

        let id_fields = government_ids
            .iter()
            .map(|(id_type, country, identifier)| {
                let normalized_key = format!(
                    "{}:{}:{}",
                    id_type.to_lowercase(),
                    country.as_deref().unwrap_or("").to_lowercase(),
                    identifier.to_lowercase()
                );
                PreparedID {
                    id_type: id_type.clone(),
                    country: country.clone().unwrap_or_default(),
                    identifier: identifier.clone(),
                    normalized_key,
                }
            })
            .collect();

        PreparedFields {
            name: normalized.clone(),
            script: detect_script(&normalized),
            name_fields,
            alt_name_fields,
            historical_name_fields,
            address_fields,
            id_fields,
            name_embedding: None,
        }
    }
}

/// Tokenize a normalized string into terms (words).
fn tokenize(s: &str) -> Vec<String> {
    s.split_whitespace()
        .filter(|w| !w.is_empty())
        .map(|w| w.to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_build_prepared() {
        let pf = PreparedFields::build(
            "Nicolas Maduro Moros",
            &["Nicolas MADURO".into()],
            &[("Former Name", "President")],
            &[(
                Some("Venezuela".into()),
                Some("Caracas".into()),
                Some("Miraflores Palace".into()),
                Some("1010".into()),
            )],
            &[("cedula".into(), Some("Venezuela".into()), "5892464".into())],
        );

        assert_eq!(pf.name, "nicolas maduro moros");
        assert_eq!(pf.name_fields, vec!["nicolas", "maduro", "moros"]);
        assert_eq!(pf.alt_name_fields.len(), 1);
        assert_eq!(pf.alt_name_fields[0], vec!["nicolas", "maduro"]);
        assert_eq!(pf.historical_name_fields.len(), 1);
        assert_eq!(pf.address_fields.len(), 1);
        assert_eq!(pf.address_fields[0].city_lower, "caracas");
        assert_eq!(pf.id_fields.len(), 1);
        assert_eq!(pf.id_fields[0].normalized_key, "cedula:venezuela:5892464");
    }
}
