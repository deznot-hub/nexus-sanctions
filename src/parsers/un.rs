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
    build_primary_name, NormalizedAddress, NormalizedAlias, NormalizedBirthDate, NormalizedDocument,
    NormalizedEntity,
};
use crate::parsers::SanctionParser;

pub struct UnParser;

#[async_trait]
impl SanctionParser for UnParser {
    fn source(&self) -> &'static str {
        "un"
    }

    #[allow(unused_assignments, unused_variables)]
    async fn parse_file(
        &self,
        path: &Path,
        on_entity: &mut (dyn FnMut(NormalizedEntity) -> Result<()> + Send),
    ) -> Result<usize> {
        let file = File::open(path).await.context("open UN XML")?;
        let mut reader = Reader::from_reader(tokio::io::BufReader::new(file));
        reader.config_mut().trim_text(true);

        let mut buf = Vec::new();
        let mut count = 0usize;
        let mut current: Option<UnEntity> = None;
        let mut current_tag = String::new();
        let mut current_text = String::new();
        let mut in_individuals = false;
        let mut in_entities = false;
        let mut current_section = EntitySection::None;

        loop {
            buf.clear();
            let event = reader.read_event_into_async(&mut buf).await?;
            match event {
                Event::Start(e) => {
                    let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                    match name.as_str() {
                        "INDIVIDUALS" => in_individuals = true,
                        "ENTITIES" => in_entities = true,
                        "INDIVIDUAL" if in_individuals => {
                            current = Some(UnEntity::new("individual"));
                            current_section = EntitySection::Root;
                        }
                        "ENTITY" if in_entities => {
                            current = Some(UnEntity::new("entity"));
                            current_section = EntitySection::Root;
                        }
                        "INDIVIDUAL_ALIAS" | "ENTITY_ALIAS" => {
                            current_section = EntitySection::Alias;
                            if let Some(ref mut ent) = current {
                                ent.current_alias_quality = String::new();
                                ent.current_alias_name = String::new();
                            }
                        }
                        "INDIVIDUAL_ADDRESS" | "ENTITY_ADDRESS" => {
                            current_section = EntitySection::Address;
                        }
                        "INDIVIDUAL_DATE_OF_BIRTH" => {
                            current_section = EntitySection::BirthDate;
                        }
                        "INDIVIDUAL_PLACE_OF_BIRTH" => {
                            current_section = EntitySection::BirthPlace;
                        }
                        "INDIVIDUAL_DOCUMENT" => {
                            current_section = EntitySection::Document;
                        }
                        "NATIONALITY" => {
                            current_section = EntitySection::Nationality;
                        }
                        "LAST_DAY_UPDATED" => {
                            current_section = EntitySection::LastDayUpdated;
                        }
                        _ => {}
                    }
                    current_tag = name;
                    current_text.clear();
                }
                Event::Text(e) => {
                    current_text.push_str(&e.unescape()?);
                }
                Event::End(e) => {
                    let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                    let text = current_text.trim().to_string();

                    match name.as_str() {
                        "INDIVIDUALS" => in_individuals = false,
                        "ENTITIES" => in_entities = false,
                        "INDIVIDUAL" | "ENTITY" => {
                            if let Some(ent) = current.take() {
                                let normalized = ent.into_normalized();
                                on_entity(normalized)?;
                                count += 1;
                            }
                            current_section = EntitySection::None;
                        }
                        "INDIVIDUAL_ALIAS" | "ENTITY_ALIAS" => {
                            if let Some(ref mut ent) = current {
                                let alias_name = std::mem::take(&mut ent.current_alias_name);
                                let quality = if ent.current_alias_quality.is_empty() {
                                    None
                                } else {
                                    Some(ent.current_alias_quality.clone())
                                };
                                if !alias_name.is_empty() {
                                    ent.aliases.push(NormalizedAlias {
                                        alias_name,
                                        alias_type: None,
                                        quality,
                                    });
                                }
                            }
                            current_section = EntitySection::Root;
                        }
                        "INDIVIDUAL_ADDRESS" | "ENTITY_ADDRESS" => {
                            if let Some(ref mut ent) = current {
                                if !ent.current_address_country.is_empty()
                                    || !ent.current_address_city.is_empty()
                                {
                                    ent.addresses.push(NormalizedAddress {
                                        country: take_if_nonempty(&mut ent.current_address_country),
                                        city: take_if_nonempty(&mut ent.current_address_city),
                                        state: None,
                                        zip_code: None,
                                        address_line: None,
                                        raw_data: json!({}),
                                    });
                                }
                            }
                            current_section = EntitySection::Root;
                        }
                        "INDIVIDUAL_DATE_OF_BIRTH" => {
                            if let Some(ref mut ent) = current {
                                let year = ent.current_birth_year.take();
                                ent.birth_dates.push(NormalizedBirthDate {
                                    birth_date: None,
                                    birth_year: year,
                                    birth_place: None,
                                    country: None,
                                    is_circa: ent.current_birth_circa,
                                });
                            }
                            current_section = EntitySection::Root;
                        }
                        "INDIVIDUAL_PLACE_OF_BIRTH" => {
                            if let Some(ref mut ent) = current {
                                if let Some(ref mut bd) = ent.birth_dates.last_mut() {
                                    bd.birth_place = take_if_nonempty(&mut ent.current_birth_place);
                                    bd.country = take_if_nonempty(&mut ent.current_birth_country);
                                }
                            }
                            current_section = EntitySection::Root;
                        }
                        "INDIVIDUAL_DOCUMENT" => {
                            if let Some(ref mut ent) = current {
                                if !ent.current_doc_number.is_empty() {
                                    ent.documents.push(NormalizedDocument {
                                        doc_type: take_if_nonempty(&mut ent.current_doc_type),
                                        doc_number: take_if_nonempty(&mut ent.current_doc_number),
                                        country: take_if_nonempty(&mut ent.current_doc_country),
                                        raw_data: json!({}),
                                    });
                                }
                            }
                            current_section = EntitySection::Root;
                        }
                        "NATIONALITY" => {
                            if let Some(ref mut ent) = current {
                                if !ent.current_nationality.is_empty() {
                                    ent.nationalities.push(ent.current_nationality.clone());
                                }
                            }
                            current_section = EntitySection::Root;
                        }
                        "LAST_DAY_UPDATED" => {
                            current_section = EntitySection::Root;
                        }
                        _ => {
                            // Leaf elements — store into current entity
                            if let Some(ref mut ent) = current {
                                match (current_section, name.as_str(), text.is_empty()) {
                                    (EntitySection::Root, "DATAID", false) => ent.data_id = text,
                                    (EntitySection::Root, "FIRST_NAME", false) => {
                                        ent.first_name = Some(text);
                                    }
                                    (EntitySection::Root, "SECOND_NAME", false) => {
                                        ent.last_name = Some(text);
                                    }
                                    (EntitySection::Root, "UN_LIST_TYPE", false) => {
                                        ent.program = Some(text);
                                    }
                                    (EntitySection::Root, "REFERENCE_NUMBER", false) => {
                                        ent.reference_number = Some(text);
                                    }
                                    (EntitySection::Root, "LISTED_ON", false) => {
                                        ent.listed_on = parse_date(&text);
                                    }
                                    (EntitySection::Root, "GENDER", false) => {
                                        ent.gender = Some(text);
                                    }
                                    (EntitySection::Root, "COMMENTS1", false) => {
                                        ent.comments = Some(text);
                                    }
                                    (EntitySection::Root, "DESIGNATION", false) => {
                                        // Could be multiple — just take last
                                    }
                                    (EntitySection::Alias, "ALIAS_NAME", false) => {
                                        ent.current_alias_name = text;
                                    }
                                    (EntitySection::Alias, "QUALITY", false) => {
                                        ent.current_alias_quality = text;
                                    }
                                    (EntitySection::Address, "COUNTRY", false) => {
                                        ent.current_address_country = text;
                                    }
                                    (EntitySection::Address, "CITY", false) => {
                                        ent.current_address_city = text;
                                    }
                                    (EntitySection::Address, "NOTE", _) => {}
                                    (EntitySection::BirthDate, "YEAR", false) => {
                                        ent.current_birth_year = text.parse().ok();
                                    }
                                    (EntitySection::BirthDate, "TYPE_OF_DATE", false) => {
                                        ent.current_birth_circa = text == "BETWEEN" || text == "APPROXIMATELY";
                                    }
                                    (EntitySection::BirthPlace, "COUNTRY", false) => {
                                        ent.current_birth_country = text;
                                    }
                                    (EntitySection::BirthPlace, "CITY", false) => {
                                        ent.current_birth_place = text;
                                    }
                                    (EntitySection::Document, "TYPE_OF_DOCUMENT", false) => {
                                        ent.current_doc_type = text;
                                    }
                                    (EntitySection::Document, "NUMBER", false) => {
                                        ent.current_doc_number = text;
                                    }
                                    (EntitySection::Document, "ISSUING_COUNTRY", false) => {
                                        ent.current_doc_country = text;
                                    }
                                    (EntitySection::Nationality, "VALUE", false) => {
                                        ent.current_nationality = text;
                                    }
                                    (EntitySection::LastDayUpdated, "VALUE", false) => {
                                        ent.last_updated = parse_date(&text);
                                    }
                                    _ => {}
                                }
                            }
                        }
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

#[derive(PartialEq, Copy, Clone)]
enum EntitySection {
    None,
    Root,
    Alias,
    Address,
    BirthDate,
    BirthPlace,
    Document,
    Nationality,
    LastDayUpdated,
}

struct UnEntity {
    entity_type: String,
    data_id: String,
    first_name: Option<String>,
    last_name: Option<String>,
    program: Option<String>,
    reference_number: Option<String>,
    listed_on: Option<chrono::NaiveDate>,
    last_updated: Option<chrono::NaiveDate>,
    gender: Option<String>,
    comments: Option<String>,
    aliases: Vec<NormalizedAlias>,
    documents: Vec<NormalizedDocument>,
    addresses: Vec<NormalizedAddress>,
    nationalities: Vec<String>,
    birth_dates: Vec<NormalizedBirthDate>,
    // Temp fields for current sub-element
    current_alias_name: String,
    current_alias_quality: String,
    current_address_country: String,
    current_address_city: String,
    current_birth_year: Option<i32>,
    current_birth_circa: bool,
    current_birth_country: String,
    current_birth_place: String,
    current_doc_type: String,
    current_doc_number: String,
    current_doc_country: String,
    current_nationality: String,
}

impl UnEntity {
    fn new(entity_type: &str) -> Self {
        Self {
            entity_type: entity_type.to_string(),
            data_id: String::new(),
            first_name: None,
            last_name: None,
            program: None,
            reference_number: None,
            listed_on: None,
            last_updated: None,
            gender: None,
            comments: None,
            aliases: vec![],
            documents: vec![],
            addresses: vec![],
            nationalities: vec![],
            birth_dates: vec![],
            current_alias_name: String::new(),
            current_alias_quality: String::new(),
            current_address_country: String::new(),
            current_address_city: String::new(),
            current_birth_year: None,
            current_birth_circa: false,
            current_birth_country: String::new(),
            current_birth_place: String::new(),
            current_doc_type: String::new(),
            current_doc_number: String::new(),
            current_doc_country: String::new(),
            current_nationality: String::new(),
        }
    }

    fn into_normalized(self) -> NormalizedEntity {
        let primary_name = build_primary_name(
            self.first_name.as_deref(),
            self.last_name.as_deref(),
            None,
        );

        NormalizedEntity {
            source: "un".into(),
            external_id: self.data_id,
            entity_type: self.entity_type,
            primary_name,
            first_name: self.first_name,
            last_name: self.last_name,
            title: None,
            designation: None,
            gender: self.gender,
            listed_on: self.listed_on,
            last_updated: self.last_updated,
            comments: self.comments,
            reference_number: self.reference_number,
            program: self.program,
            aliases: self.aliases,
            documents: self.documents,
            addresses: self.addresses,
            nationalities: self.nationalities,
            birth_dates: self.birth_dates,
            raw_data: json!({}),
        }
    }
}

fn parse_date(s: &str) -> Option<chrono::NaiveDate> {
    chrono::NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").ok()
}

fn take_if_nonempty(s: &mut String) -> Option<String> {
    let trimmed = s.trim().to_string();
    if trimmed.is_empty() {
        None
    } else {
        let result = trimmed;
        s.clear();
        Some(result)
    }
}
