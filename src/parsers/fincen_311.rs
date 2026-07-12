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
use std::path::Path;
use tokio::fs;

use crate::normalizer::{NormalizedEntity, NormalizedAddress};
use crate::parsers::SanctionParser;

/// Parser for FinCEN 311 Special Measures via OpenSanctions dataset.
/// The URL points to an index.json which contains a link to entities.ftm.json (FollowTheMoney format).
pub struct FinCen311Parser;

#[async_trait]
impl SanctionParser for FinCen311Parser {
    fn source(&self) -> &'static str {
        "fincen_311"
    }

    async fn parse_file(
        &self,
        path: &Path,
        on_entity: &mut (dyn FnMut(NormalizedEntity) -> Result<()> + Send),
    ) -> Result<usize> {
        let content = fs::read_to_string(path).await?;
        let index: serde_json::Value = serde_json::from_str(&content)?;

        // Find the entities.ftm.json URL from the resources array
        let ftm_url = index.get("resources")
            .and_then(|v| v.as_array())
            .and_then(|arr| {
                arr.iter()
                    .find(|r| r.get("name").and_then(|n| n.as_str()) == Some("entities.ftm.json"))
                    .and_then(|r| r.get("url").and_then(|u| u.as_str()).map(|s| s.to_string()))
            })
            .ok_or_else(|| anyhow::anyhow!("entities.ftm.json URL not found in index.json"))?;

        // Download the FTM JSON
        let client = reqwest::Client::new();
        let resp = client.get(&ftm_url).send().await?.error_for_status()?;
        let ftm_content = resp.text().await?;

        // Parse JSON Lines (one entity per line)
        let mut count = 0usize;
        for line in ftm_content.lines() {
            if line.trim().is_empty() {
                continue;
            }
            let entity: serde_json::Value = match serde_json::from_str(line) {
                Ok(v) => v,
                Err(_) => continue,
            };

            // Only process target entities (skip Sanction schema entries)
            let is_target = entity.get("target").and_then(|v| v.as_bool()).unwrap_or(false);
            if !is_target {
                continue;
            }
            let schema = entity.get("schema").and_then(|v| v.as_str()).unwrap_or("");
            if schema == "Sanction" || schema == "Thing" {
                continue;
            }

            let name = entity.get("caption")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if name.is_empty() {
                continue;
            }

            let external_id = entity.get("id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();

            let entity_type = match schema {
                "Company" | "Organization" => "entity",
                "PublicBody" => "entity",
                "Person" => "individual",
                _ => "entity",
            }.to_string();

            let properties = entity.get("properties").unwrap_or(&serde_json::Value::Null);

            let country = properties.get("country")
                .and_then(|v| v.as_array())
                .and_then(|arr| arr.first())
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());

            let mut addresses = vec![];
            if let Some(c) = &country {
                addresses.push(NormalizedAddress {
                    country: Some(c.clone()),
                    city: None,
                    state: None,
                    zip_code: None,
                    address_line: None,
                    raw_data: serde_json::json!({}),
                });
            }

            let program = properties.get("topics")
                .and_then(|v| v.as_array())
                .and_then(|arr| arr.first())
                .and_then(|v| v.as_str())
                .map(|s| match s {
                    "sanction" => "FinCEN 311 Special Measure".to_string(),
                    "reg.warn" => "FinCEN 311 Warning".to_string(),
                    _ => format!("FinCEN 311 ({})", s),
                })
                .unwrap_or_else(|| "FinCEN 311 Finding".to_string());

            let entity = NormalizedEntity {
                source: "fincen_311".into(),
                external_id,
                entity_type,
                primary_name: name,
                first_name: None,
                last_name: None,
                title: None,
                designation: None,
                gender: None,
                listed_on: None,
                last_updated: None,
                comments: properties.get("description")
                    .and_then(|v| v.as_array())
                    .and_then(|arr| arr.first())
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string()),
                reference_number: None,
                program: Some(program),
                aliases: vec![],
                documents: vec![],
                addresses,
                nationalities: country.map(|c| vec![c]).unwrap_or_default(),
                birth_dates: vec![],
                raw_data: entity.clone(),
            };

            on_entity(entity)?;
            count += 1;
        }

        Ok(count)
    }
}
