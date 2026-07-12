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
use async_trait::async_trait;
use chrono::Datelike;
use std::path::Path;
use tokio::fs;

use crate::normalizer::{
    NormalizedAddress, NormalizedAlias, NormalizedBirthDate, NormalizedDocument,
    NormalizedEntity,
};
use crate::parsers::SanctionParser;

/// Parser for US Consolidated Screening List (CSV format from data.trade.gov).
pub struct UsCslParser;

#[async_trait]
impl SanctionParser for UsCslParser {
    fn source(&self) -> &'static str {
        "us_csl"
    }

    async fn parse_file(
        &self,
        path: &Path,
        on_entity: &mut (dyn FnMut(NormalizedEntity) -> Result<()> + Send),
    ) -> Result<usize> {
        let content = fs::read_to_string(path).await?;

        let mut reader = csv::ReaderBuilder::new()
            .has_headers(true)
            .flexible(true)
            .from_reader(content.as_bytes());

        let headers: Vec<String> = reader
            .headers()?
            .iter()
            .map(|h| h.to_lowercase().trim().to_string())
            .collect();

        let mut count = 0usize;
        for record in reader.records() {
            let record = record?;
            let row: std::collections::HashMap<String, String> = headers
                .iter()
                .zip(record.iter())
                .map(|(h, v)| (h.clone(), v.trim().to_string()))
                .collect();

            let name = row.get("name").cloned().unwrap_or_default();
            if name.is_empty() {
                continue;
            }

            // Skip SDN records — already imported via OFAC parser
            let source_info = row.get("source").cloned().unwrap_or_default();
            if source_info.to_lowercase().contains("specially designated nationals") {
                continue;
            }

            let external_id = row
                .get("_id")
                .or_else(|| row.get("entity_number"))
                .cloned()
                .unwrap_or_else(|| format!("us_csl_{}", count + 1));

            let entity_type = row
                .get("type")
                .map(|s| match s.to_lowercase().as_str() {
                    "individual" | "person" => "individual",
                    "entity" | "organization" | "organisation" => "entity",
                    "vessel" | "ship" => "vessel",
                    "aircraft" | "plane" => "aircraft",
                    _ => "entity",
                })
                .unwrap_or("entity")
                .to_string();

            let program = row.get("programs").map(|s| s.to_string());

            // Parse alt_names (semicolon-separated)
            let aliases: Vec<NormalizedAlias> = row
                .get("alt_names")
                .filter(|s| !s.is_empty())
                .map(|s| {
                    s.split(';')
                        .map(|n| n.trim())
                        .filter(|n| !n.is_empty())
                        .map(|n| NormalizedAlias {
                            alias_name: n.to_string(),
                            alias_type: Some("alt_name".into()),
                            quality: None,
                        })
                        .collect()
                })
                .unwrap_or_default();

            // Parse addresses (semicolon-separated, each comma-delimited within)
            let addresses: Vec<NormalizedAddress> = row
                .get("addresses")
                .filter(|s| !s.is_empty())
                .map(|s| {
                    s.split(';')
                        .map(|a| a.trim())
                        .filter(|a| !a.is_empty())
                        .map(parse_csv_address)
                        .collect()
                })
                .unwrap_or_default();

            // Parse ids (semicolon-separated, each "type, number, country")
            let documents: Vec<NormalizedDocument> = row
                .get("ids")
                .filter(|s| !s.is_empty())
                .map(|s| {
                    s.split(';')
                        .map(|id| id.trim())
                        .filter(|id| !id.is_empty())
                        .map(parse_csv_id)
                        .collect()
                })
                .unwrap_or_default();

            // Parse dates_of_birth (semicolon-separated years or dates)
            let mut birth_dates: Vec<NormalizedBirthDate> = row
                .get("dates_of_birth")
                .filter(|s| !s.is_empty())
                .map(|s| {
                    s.split(';')
                        .map(|d| d.trim())
                        .filter(|d| !d.is_empty())
                        .map(parse_csv_birth_date)
                        .collect()
                })
                .unwrap_or_default();

            // Parse nationalities (semicolon-separated country codes)
            let nationalities: Vec<String> = row
                .get("nationalities")
                .filter(|s| !s.is_empty())
                .map(|s| {
                    s.split(';')
                        .map(|n| n.trim())
                        .filter(|n| !n.is_empty())
                        .map(|n| n.to_string())
                        .collect()
                })
                .unwrap_or_default();

            // Parse places_of_birth and merge into birth_dates
            let birth_places: Vec<String> = row
                .get("places_of_birth")
                .filter(|s| !s.is_empty())
                .map(|s| {
                    s.split(';')
                        .map(|p| p.trim())
                        .filter(|p| !p.is_empty())
                        .map(|p| p.to_string())
                        .collect()
                })
                .unwrap_or_default();

            // Merge birth places into existing birth_dates, or create new entries
            if !birth_places.is_empty() {
                if birth_dates.is_empty() {
                    for place in &birth_places {
                        birth_dates.push(NormalizedBirthDate {
                            birth_date: None,
                            birth_year: None,
                            birth_place: Some(place.clone()),
                            country: None,
                            is_circa: false,
                        });
                    }
                } else {
                    for (i, place) in birth_places.iter().enumerate() {
                        if let Some(bd) = birth_dates.get_mut(i) {
                            bd.birth_place = Some(place.clone());
                        }
                    }
                }
            }

            let comments = row.get("remarks").filter(|s| !s.is_empty()).cloned();

            let entity = NormalizedEntity {
                source: "us_csl".into(),
                external_id,
                entity_type,
                primary_name: name,
                first_name: None,
                last_name: None,
                title: row.get("title").filter(|s| !s.is_empty()).cloned(),
                designation: None,
                gender: None,
                listed_on: row.get("start_date").and_then(|s| {
                    chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()
                }),
                last_updated: None,
                comments,
                reference_number: row.get("entity_number").filter(|s| !s.is_empty()).cloned(),
                program: program.or_else(|| Some(source_info.clone())),
                aliases,
                documents,
                addresses,
                nationalities,
                birth_dates,
                raw_data: serde_json::json!(row),
            };

            on_entity(entity)?;
            count += 1;
        }

        Ok(count)
    }
}

/// Parse a single CSV address string like "29, Bolshaya Morskaya str., St. Petersburg, 190000, RU"
/// into a NormalizedAddress. The last part is country code, second-to-last is city
/// (or postal code + city), rest is address line.
fn parse_csv_address(s: &str) -> NormalizedAddress {
    let parts: Vec<&str> = s.split(',').map(|p| p.trim()).collect();
    match parts.len() {
        0 => NormalizedAddress {
            country: None,
            city: None,
            state: None,
            zip_code: None,
            address_line: None,
            raw_data: serde_json::json!({}),
        },
        1 => NormalizedAddress {
            country: None,
            city: None,
            state: None,
            zip_code: None,
            address_line: Some(parts[0].to_string()),
            raw_data: serde_json::json!({}),
        },
        2 => NormalizedAddress {
            country: Some(parts[1].to_string()),
            city: Some(parts[0].to_string()),
            state: None,
            zip_code: None,
            address_line: None,
            raw_data: serde_json::json!({}),
        },
        3 => NormalizedAddress {
            country: Some(parts[2].to_string()),
            city: Some(parts[1].to_string()),
            state: None,
            zip_code: None,
            address_line: Some(parts[0].to_string()),
            raw_data: serde_json::json!({}),
        },
        _ => {
            // 4+ parts: last = country, second-to-last = postal_code (if numeric) or city,
            // third-to-last = city, rest = address line
            let country = parts.last().map(|s| s.to_string());
            let zip_code = if parts.len() >= 4 {
                let candidate = parts[parts.len() - 2];
                if candidate.chars().all(|c| c.is_ascii_digit()) {
                    Some(candidate.to_string())
                } else {
                    None
                }
            } else {
                None
            };
            let city_idx = if zip_code.is_some() {
                parts.len() - 3
            } else {
                parts.len() - 2
            };
            let city = parts.get(city_idx).map(|s| s.to_string());
            let addr_end = if zip_code.is_some() {
                parts.len() - 3
            } else {
                parts.len() - 2
            };
            let address_line = parts[..addr_end].join(", ");
            NormalizedAddress {
                country,
                city,
                state: None,
                zip_code,
                address_line: Some(address_line),
                raw_data: serde_json::json!({}),
            }
        }
    }
}

/// Parse a single CSV id string like "Registration Number, 1027700342890, RU"
fn parse_csv_id(s: &str) -> NormalizedDocument {
    let parts: Vec<&str> = s.split(',').map(|p| p.trim()).collect();
    NormalizedDocument {
        doc_type: parts.first().map(|s| s.to_string()),
        doc_number: parts.get(1).map(|s| s.to_string()),
        country: parts.get(2).map(|s| s.to_string()),
        raw_data: serde_json::json!({}),
    }
}

/// Parse a birth date string (year only or full date)
fn parse_csv_birth_date(s: &str) -> NormalizedBirthDate {
    let trimmed = s.trim();
    if let Ok(date) = chrono::NaiveDate::parse_from_str(trimmed, "%Y-%m-%d") {
        NormalizedBirthDate {
            birth_date: Some(date),
            birth_year: Some(date.year()),
            birth_place: None,
            country: None,
            is_circa: false,
        }
    } else if let Ok(year) = trimmed.parse::<i32>() {
        NormalizedBirthDate {
            birth_date: None,
            birth_year: Some(year),
            birth_place: None,
            country: None,
            is_circa: true,
        }
    } else {
        NormalizedBirthDate {
            birth_date: None,
            birth_year: None,
            birth_place: None,
            country: None,
            is_circa: false,
        }
    }
}
