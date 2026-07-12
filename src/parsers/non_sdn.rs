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
use quick_xml::events::Event;
use quick_xml::Reader;
use serde_json::json;
use std::path::Path;
use tokio::fs::File;

use crate::normalizer::{
    NormalizedAlias, NormalizedBirthDate, NormalizedEntity,
};
use crate::parsers::SanctionParser;

/// Parser for OFAC Non-SDN list (CONS_ADVANCED.XML).
/// Uses the same Advanced XML schema as SDN_ADVANCED.XML.
pub struct NonSdnParser;

#[async_trait]
impl SanctionParser for NonSdnParser {
    fn source(&self) -> &'static str {
        "non_sdn"
    }

    #[allow(unused_assignments, unused_variables)]
    async fn parse_file(
        &self,
        path: &Path,
        on_entity: &mut (dyn FnMut(NormalizedEntity) -> Result<()> + Send),
    ) -> Result<usize> {
        let file = File::open(path).await.context("open Non-SDN XML")?;
        let mut reader = Reader::from_reader(tokio::io::BufReader::new(file));
        reader.config_mut().trim_text(true);

        let mut buf = Vec::new();
        let mut count = 0usize;
        let mut current_text = String::new();

        let mut in_distinct_parties = false;
        let mut current: Option<NonSdnEntity> = None;

        // Alias parsing state
        let mut in_alias = false;
        let mut current_alias_is_primary = false;
        let mut current_alias_low_quality = false;
        let mut current_alias_parts: Vec<String> = Vec::new();

        // DocumentedName parsing
        let mut in_documented_name = false;
        let mut in_documented_name_part = false;
        let mut in_name_part_value = false;

        // Feature parsing (birth date)
        let mut in_feature = false;
        let mut current_feature_type_id: Option<String> = None;
        let mut in_date_period = false;
        let mut in_start = false;
        let mut in_from = false;
        let mut current_year: Option<i32> = None;
        let mut current_month: Option<u32> = None;
        let mut current_day: Option<u32> = None;

        // Feature parsing (birth place)
        let mut in_version_detail = false;

        loop {
            buf.clear();
            let event = reader.read_event_into_async(&mut buf).await?;
            match event {
                Event::Start(e) => {
                    let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                    let local = strip_namespace(&name);

                    match local.as_str() {
                        "DistinctParties" => in_distinct_parties = true,
                        "DistinctParty" if in_distinct_parties => {
                            current = Some(NonSdnEntity::new());
                        }
                        "Profile" if current.is_some() => {
                            for attr in e.attributes().flatten() {
                                let key =
                                    String::from_utf8_lossy(attr.key.as_ref()).to_string();
                                let val =
                                    attr.unescape_value().unwrap_or_default().to_string();
                                match key.as_str() {
                                    "ID" => {
                                        if let Some(ref mut ent) = current {
                                            ent.external_id = val;
                                        }
                                    }
                                    "PartySubTypeID" => {
                                        if let Some(ref mut ent) = current {
                                            ent.entity_type = match val.as_str() {
                                                "4" => "individual",
                                                "3" => "entity",
                                                "1" => "vessel",
                                                "2" => "aircraft",
                                                _ => "entity",
                                            }
                                            .into();
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                        "Alias" if current.is_some() => {
                            in_alias = true;
                            current_alias_is_primary = false;
                            current_alias_low_quality = false;
                            current_alias_parts.clear();
                            for attr in e.attributes().flatten() {
                                let key =
                                    String::from_utf8_lossy(attr.key.as_ref()).to_string();
                                let val =
                                    attr.unescape_value().unwrap_or_default().to_string();
                                match key.as_str() {
                                    "Primary" => current_alias_is_primary = val == "true",
                                    "LowQuality" => current_alias_low_quality = val == "true",
                                    _ => {}
                                }
                            }
                        }
                        "DocumentedName" if in_alias => {
                            in_documented_name = true;
                        }
                        "DocumentedNamePart" if in_documented_name => {
                            in_documented_name_part = true;
                        }
                        "NamePartValue" if in_documented_name_part => {
                            in_name_part_value = true;
                        }
                        "Feature" if current.is_some() => {
                            in_feature = true;
                            current_feature_type_id = None;
                            for attr in e.attributes().flatten() {
                                let key =
                                    String::from_utf8_lossy(attr.key.as_ref()).to_string();
                                let val =
                                    attr.unescape_value().unwrap_or_default().to_string();
                                if key == "FeatureTypeID" {
                                    current_feature_type_id = Some(val);
                                }
                            }
                        }
                        "DatePeriod" if in_feature => {
                            in_date_period = true;
                        }
                        "Start" if in_date_period => {
                            in_start = true;
                        }
                        "From" if in_start => {
                            in_from = true;
                            current_year = None;
                            current_month = None;
                            current_day = None;
                        }
                        "VersionDetail" if in_feature => {
                            in_version_detail = true;
                        }
                        _ => {}
                    }
                    current_text.clear();
                }
                Event::Text(e) => {
                    current_text.push_str(&e.unescape()?);
                }
                Event::End(e) => {
                    let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                    let local = strip_namespace(&name);
                    let text = current_text.trim().to_string();

                    match local.as_str() {
                        "DistinctParties" => in_distinct_parties = false,
                        "DistinctParty" if in_distinct_parties => {
                            if let Some(ent) = current.take() {
                                if !ent.primary_name.is_empty()
                                    || !ent.external_id.is_empty()
                                {
                                    let normalized = ent.into_normalized();
                                    on_entity(normalized)?;
                                    count += 1;
                                }
                            }
                        }
                        "NamePartValue" if in_name_part_value => {
                            if !text.is_empty() {
                                current_alias_parts.push(text.clone());
                            }
                            in_name_part_value = false;
                        }
                        "DocumentedNamePart" if in_documented_name_part => {
                            in_documented_name_part = false;
                        }
                        "DocumentedName" if in_documented_name => {
                            in_documented_name = false;
                        }
                        "Alias" if in_alias => {
                            if let Some(ref mut ent) = current {
                                let parts = &current_alias_parts;
                                if !parts.is_empty() {
                                    if ent.entity_type == "individual" && parts.len() >= 2 {
                                        let last_name = &parts[0];
                                        let first_name = &parts[1];
                                        let full_name =
                                            format!("{} {}", first_name, last_name);
                                        if current_alias_is_primary
                                            && ent.primary_name.is_empty()
                                        {
                                            ent.primary_name = full_name;
                                            ent.first_name = Some(first_name.clone());
                                            ent.last_name = Some(last_name.clone());
                                        } else {
                                            ent.aliases.push(NormalizedAlias {
                                                alias_name: full_name,
                                                alias_type: None,
                                                quality: if current_alias_low_quality {
                                                    Some("low".into())
                                                } else {
                                                    None
                                                },
                                            });
                                        }
                                    } else {
                                        let whole_name = parts.join(" ");
                                        if current_alias_is_primary
                                            && ent.primary_name.is_empty()
                                        {
                                            ent.primary_name = whole_name;
                                        } else if !whole_name.is_empty() {
                                            ent.aliases.push(NormalizedAlias {
                                                alias_name: whole_name,
                                                alias_type: None,
                                                quality: if current_alias_low_quality {
                                                    Some("low".into())
                                                } else {
                                                    None
                                                },
                                            });
                                        }
                                    }
                                }
                            }
                            in_alias = false;
                        }
                        "Year" if in_from => {
                            current_year = text.parse().ok();
                        }
                        "Month" if in_from => {
                            current_month = text.parse().ok();
                        }
                        "Day" if in_from => {
                            current_day = text.parse().ok();
                        }
                        "From" if in_from => {
                            in_from = false;
                            if let Some(year) = current_year {
                                if let Some(ref mut ent) = current {
                                    let date = match (current_month, current_day) {
                                        (Some(m), Some(d)) => {
                                            chrono::NaiveDate::from_ymd_opt(year, m, d)
                                        }
                                        _ => None,
                                    };
                                    ent.birth_dates.push(NormalizedBirthDate {
                                        birth_date: date,
                                        birth_year: Some(year),
                                        birth_place: None,
                                        country: None,
                                        is_circa: false,
                                    });
                                }
                            }
                            current_year = None;
                            current_month = None;
                            current_day = None;
                        }
                        "VersionDetail" if in_version_detail => {
                            // FeatureTypeID 9 = birth place
                            if let Some(ref ftid) = current_feature_type_id {
                                if ftid == "9" && !text.is_empty() {
                                    if let Some(ref mut ent) = current {
                                        if let Some(ref mut bd) = ent.birth_dates.last_mut() {
                                            bd.birth_place = Some(text.clone());
                                        } else {
                                            ent.birth_dates.push(NormalizedBirthDate {
                                                birth_date: None,
                                                birth_year: None,
                                                birth_place: Some(text.clone()),
                                                country: None,
                                                is_circa: false,
                                            });
                                        }
                                    }
                                }
                            }
                            in_version_detail = false;
                        }
                        "Start" if in_start => {
                            in_start = false;
                        }
                        "DatePeriod" if in_date_period => {
                            in_date_period = false;
                        }
                        "Feature" if in_feature => {
                            in_feature = false;
                            current_feature_type_id = None;
                        }
                        _ => {}
                    }
                    current_text.clear();
                }
                Event::Eof => break,
                _ => {}
            }
        }

        Ok(count)
    }
}

fn strip_namespace(tag: &str) -> String {
    if let Some(pos) = tag.rfind(':') {
        tag[pos + 1..].to_string()
    } else {
        tag.to_string()
    }
}

struct NonSdnEntity {
    external_id: String,
    entity_type: String,
    primary_name: String,
    first_name: Option<String>,
    last_name: Option<String>,
    aliases: Vec<NormalizedAlias>,
    birth_dates: Vec<NormalizedBirthDate>,
}

impl NonSdnEntity {
    fn new() -> Self {
        Self {
            external_id: String::new(),
            entity_type: "entity".into(),
            primary_name: String::new(),
            first_name: None,
            last_name: None,
            aliases: vec![],
            birth_dates: vec![],
        }
    }

    fn into_normalized(self) -> NormalizedEntity {
        NormalizedEntity {
            source: "non_sdn".into(),
            external_id: self.external_id,
            entity_type: self.entity_type,
            primary_name: self.primary_name,
            first_name: self.first_name,
            last_name: self.last_name,
            title: None,
            designation: None,
            gender: None,
            listed_on: None,
            last_updated: None,
            comments: None,
            reference_number: None,
            program: Some("OFAC Non-SDN".into()),
            aliases: self.aliases,
            documents: vec![],
            addresses: vec![],
            nationalities: vec![],
            birth_dates: self.birth_dates,
            raw_data: json!({}),
        }
    }
}
