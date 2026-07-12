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

use anyhow::{Context, Result};
use async_trait::async_trait;
use serde::Deserialize;
use std::path::Path;
use tokio::fs;

use crate::normalizer::{NormalizedAddress, NormalizedAlias, NormalizedBirthDate, NormalizedEntity};
use crate::parsers::SanctionParser;

/// Parser for OpenSanctions data in Senzing JSON format.
/// Each line is a JSON object with fields like RECORD_ID, NAME_FULL, NAME_FIRST, NAME_LAST, ADDRESS_FULL, etc.
/// Source: https://data.opensanctions.org/datasets/latest/
pub struct OpenSanctionsParser;

#[async_trait]
impl SanctionParser for OpenSanctionsParser {
    fn source(&self) -> &'static str {
        "opensanctions"
    }

    async fn parse_file(
        &self,
        path: &Path,
        on_entity: &mut (dyn FnMut(NormalizedEntity) -> Result<()> + Send),
    ) -> Result<usize> {
        let content = fs::read_to_string(path)
            .await
            .context("read OpenSanctions JSON file")?;

        let mut count = 0usize;

        // Senzing format: one JSON object per line (NDJSON)
        for line in content.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with("//") {
                continue;
            }

            let record: SenzingRecord = match serde_json::from_str(line) {
                Ok(r) => r,
                Err(e) => {
                    tracing::warn!("[opensanctions] skip malformed line: {}", e);
                    continue;
                }
            };

            let entity = record_to_entity(&record);
            on_entity(entity)?;
            count += 1;
        }

        Ok(count)
    }
}

/// Senzing JSON record structure (subset of fields used by OpenSanctions).
#[derive(Debug, Deserialize)]
struct SenzingRecord {
    #[serde(rename = "RECORD_ID")]
    record_id: String,
    #[serde(rename = "DATA_SOURCE", default)]
    data_source: Option<String>,
    #[serde(rename = "ENTITY_TYPE", default)]
    entity_type: Option<String>,
    // Name fields
    #[serde(rename = "NAME_FULL", default)]
    name_full: Option<String>,
    #[serde(rename = "NAME_FIRST", default)]
    name_first: Option<String>,
    #[serde(rename = "NAME_LAST", default)]
    name_last: Option<String>,
    #[serde(rename = "NAME_ORG", default)]
    name_org: Option<String>,
    // Aliases
    #[serde(rename = "AKA_AS_ARRAY", default)]
    aka_array: Vec<SenzingAlias>,
    // Address
    #[serde(rename = "ADDR_FULL", default)]
    addr_full: Option<String>,
    #[serde(rename = "ADDR_CITY", default)]
    addr_city: Option<String>,
    #[serde(rename = "ADDR_COUNTRY", default)]
    addr_country: Option<String>,
    #[serde(rename = "ADDR_POSTAL_CODE", default)]
    addr_postal_code: Option<String>,
    #[serde(rename = "ADDR_STATE", default)]
    addr_state: Option<String>,
    // Dates
    #[serde(rename = "DATE_OF_BIRTH", default)]
    date_of_birth: Option<String>,
    #[serde(rename = "BIRTH_YEAR", default)]
    birth_year: Option<i32>,
    #[serde(rename = "BIRTH_PLACE", default)]
    birth_place: Option<String>,
    // Other
    #[serde(rename = "NATIONALITY", default)]
    nationality: Option<String>,
    #[serde(rename = "ID_NUMBER", default)]
    id_number: Option<String>,
    #[serde(rename = "ID_TYPE", default)]
    id_type: Option<String>,
    #[serde(rename = "CATEGORY", default)]
    category: Option<String>,
    #[serde(rename = "SUBJECT_TYPE", default)]
    subject_type: Option<String>,
    // Sanctions-specific
    #[serde(rename = "SANCTIONS_PROGRAM", default)]
    sanctions_program: Option<String>,
    #[serde(rename = "SANCTIONS_LIST", default)]
    sanctions_list: Option<String>,
    #[serde(rename = "REFERENCE_NUMBER", default)]
    reference_number: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SenzingAlias {
    #[serde(rename = "NAME_FULL", default)]
    name_full: Option<String>,
    #[serde(rename = "NAME_FIRST", default)]
    name_first: Option<String>,
    #[serde(rename = "NAME_LAST", default)]
    name_last: Option<String>,
    #[serde(rename = "NAME_TYPE", default)]
    name_type: Option<String>,
}

fn record_to_entity(record: &SenzingRecord) -> NormalizedEntity {
    // Determine entity type
    let entity_type = record.entity_type.as_deref()
        .or(record.subject_type.as_deref())
        .unwrap_or("entity")
        .to_lowercase();
    let entity_type = match entity_type.as_str() {
        "person" | "individual" => "individual".to_string(),
        "organization" | "organisation" | "company" | "entity" => "entity".to_string(),
        "vessel" | "ship" => "vessel".to_string(),
        "aircraft" | "plane" => "aircraft".to_string(),
        _ => "entity".to_string(),
    };

    // Primary name: prefer NAME_FULL, then NAME_ORG, then first+last
    let primary_name = record.name_full.clone()
        .or_else(|| record.name_org.clone())
        .or_else(|| {
            match (&record.name_first, &record.name_last) {
                (Some(f), Some(l)) => Some(format!("{} {}", f, l)),
                (Some(f), None) => Some(f.clone()),
                (None, Some(l)) => Some(l.clone()),
                _ => None,
            }
        })
        .unwrap_or_default();

    let (first_name, last_name) = if record.name_first.is_some() || record.name_last.is_some() {
        (record.name_first.clone(), record.name_last.clone())
    } else {
        // Try to split name_full
        let parts: Vec<&str> = primary_name.split_whitespace().collect();
        if parts.len() >= 2 {
            (Some(parts[0].to_string()), Some(parts.last().unwrap().to_string()))
        } else {
            (None, None)
        }
    };

    // Aliases
    let aliases: Vec<NormalizedAlias> = record.aka_array.iter()
        .filter_map(|aka| {
            let name = aka.name_full.clone()
                .or_else(|| {
                    match (&aka.name_first, &aka.name_last) {
                        (Some(f), Some(l)) => Some(format!("{} {}", f, l)),
                        (Some(f), None) => Some(f.clone()),
                        (None, Some(l)) => Some(l.clone()),
                        _ => None,
                    }
                })?;
            Some(NormalizedAlias {
                alias_name: name,
                alias_type: aka.name_type.clone(),
                quality: None,
            })
        })
        .collect();

    // Address
    let mut addresses = Vec::new();
    if record.addr_full.is_some() || record.addr_city.is_some() || record.addr_country.is_some() {
        addresses.push(NormalizedAddress {
            country: record.addr_country.clone(),
            city: record.addr_city.clone(),
            state: record.addr_state.clone(),
            zip_code: record.addr_postal_code.clone(),
            address_line: record.addr_full.clone(),
            raw_data: serde_json::json!({}),
        });
    }

    // Birth dates
    let mut birth_dates = Vec::new();
    if let Some(dob) = &record.date_of_birth {
        if let Ok(date) = chrono::NaiveDate::parse_from_str(dob, "%Y-%m-%d") {
            birth_dates.push(NormalizedBirthDate {
                birth_date: Some(date),
                birth_year: Some(date.format("%Y").to_string().parse().unwrap_or(0)),
                birth_place: record.birth_place.clone(),
                country: record.addr_country.clone(),
                is_circa: false,
            });
        }
    } else if let Some(year) = record.birth_year {
        birth_dates.push(NormalizedBirthDate {
            birth_date: None,
            birth_year: Some(year),
            birth_place: record.birth_place.clone(),
            country: record.addr_country.clone(),
            is_circa: true,
        });
    }

    // Nationalities
    let nationalities = record.nationality.as_ref()
        .map(|n| vec![n.clone()])
        .unwrap_or_default();

    // Program
    let program = record.sanctions_program.clone()
        .or_else(|| record.sanctions_list.clone())
        .or_else(|| record.category.clone());

    // Documents
    let documents = if record.id_number.is_some() {
        vec![crate::normalizer::NormalizedDocument {
            doc_type: record.id_type.clone(),
            doc_number: record.id_number.clone(),
            country: record.addr_country.clone(),
            raw_data: serde_json::json!({}),
        }]
    } else {
        vec![]
    };

    NormalizedEntity {
        source: "opensanctions".to_string(),
        external_id: record.record_id.clone(),
        entity_type,
        primary_name,
        first_name,
        last_name,
        title: None,
        designation: None,
        gender: None,
        listed_on: None,
        last_updated: None,
        comments: record.data_source.clone(),
        reference_number: record.reference_number.clone(),
        program,
        aliases,
        documents,
        addresses,
        nationalities,
        birth_dates,
        raw_data: serde_json::json!({
            "data_source": record.data_source,
            "sanctions_list": record.sanctions_list,
        }),
    }
}
