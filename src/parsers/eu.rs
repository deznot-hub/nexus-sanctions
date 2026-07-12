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

pub struct EuParser;

#[async_trait]
impl SanctionParser for EuParser {
    fn source(&self) -> &'static str {
        "eu"
    }

    #[allow(unused_assignments, unused_variables)]
    async fn parse_file(
        &self,
        path: &Path,
        on_entity: &mut (dyn FnMut(NormalizedEntity) -> Result<()> + Send),
    ) -> Result<usize> {
        let file = File::open(path).await.context("open EU XML")?;
        let mut reader = Reader::from_reader(tokio::io::BufReader::new(file));
        reader.config_mut().trim_text(true);

        let mut buf = Vec::new();
        let mut count = 0usize;
        let mut current: Option<EuEntity> = None;
        let mut current_text = String::new();
        let mut in_sanction_entity = false;
        let mut in_name_alias = false;
        let mut in_citizenship = false;
        let mut in_birthdate = false;
        let mut in_address = false;
        let mut in_identification = false;

        loop {
            buf.clear();
            let event = reader.read_event_into_async(&mut buf).await?;
            match event {
                Event::Start(e) => {
                    let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                    match name.as_str() {
                        "sanctionEntity" => {
                            in_sanction_entity = true;
                            let mut ent = EuEntity::new();
                            // Parse attributes
                            for attr in e.attributes().flatten() {
                                let key = String::from_utf8_lossy(attr.key.as_ref()).to_string();
                                let val = attr.unescape_value().unwrap_or_default().to_string();
                                match key.as_str() {
                                    "logicalId" => ent.logical_id = val,
                                    "euReferenceNumber" => ent.eu_reference = val,
                                    "unitedNationId" => ent.un_id = val,
                                    "designationDetails" => ent.designation = Some(val),
                                    _ => {}
                                }
                            }
                            current = Some(ent);
                        }
                        "subjectType" => {
                            if let Some(ref mut ent) = current {
                                for attr in e.attributes().flatten() {
                                    let key =
                                        String::from_utf8_lossy(attr.key.as_ref()).to_string();
                                    if key == "code" {
                                        let val = attr.unescape_value().unwrap_or_default().to_string();
                                        ent.entity_type = match val.as_str() {
                                            "person" => "individual".into(),
                                            "entity" => "entity".into(),
                                            _ => "entity".into(),
                                        };
                                    }
                                }
                            }
                        }
                        "nameAlias" => {
                            in_name_alias = true;
                            if let Some(ref mut ent) = current {
                                let mut alias = EuAlias::default();
                                for attr in e.attributes().flatten() {
                                    let key =
                                        String::from_utf8_lossy(attr.key.as_ref()).to_string();
                                    let val = attr.unescape_value().unwrap_or_default().to_string();
                                    match key.as_str() {
                                        "firstName" => alias.first_name = val,
                                        "lastName" => alias.last_name = val,
                                        "wholeName" => alias.whole_name = val,
                                        "function" => alias.function = Some(val),
                                        "gender" => {
                                            if ent.gender.is_none() {
                                                ent.gender = Some(val);
                                            }
                                        }
                                        "title" => {
                                            if ent.title.is_none() {
                                                ent.title = Some(val);
                                            }
                                        }
                                        "nameLanguage" => {}
                                        "strong" => {}
                                        "regulationLanguage" => {}
                                        "logicalId" => {}
                                        _ => {}
                                    }
                                }
                                ent.current_alias = Some(alias);
                            }
                        }
                        "citizenship" => {
                            in_citizenship = true;
                            if let Some(ref mut ent) = current {
                                for attr in e.attributes().flatten() {
                                    let key =
                                        String::from_utf8_lossy(attr.key.as_ref()).to_string();
                                    let val = attr.unescape_value().unwrap_or_default().to_string();
                                    if key == "countryDescription" {
                                        ent.current_nationality = val;
                                    }
                                }
                            }
                        }
                        "birthdate" => {
                            in_birthdate = true;
                            if let Some(ref mut ent) = current {
                                let mut bd = EuBirthDate::default();
                                for attr in e.attributes().flatten() {
                                    let key =
                                        String::from_utf8_lossy(attr.key.as_ref()).to_string();
                                    let val = attr.unescape_value().unwrap_or_default().to_string();
                                    match key.as_str() {
                                        "year" => bd.year = val.parse().ok(),
                                        "city" => bd.city = Some(val),
                                        "countryDescription" => bd.country = Some(val),
                                        "circa" => bd.circa = val == "true",
                                        _ => {}
                                    }
                                }
                                ent.current_birthdate = Some(bd);
                            }
                        }
                        "address" => {
                            in_address = true;
                            if let Some(ref mut ent) = current {
                                let mut addr = EuAddress::default();
                                for attr in e.attributes().flatten() {
                                    let key =
                                        String::from_utf8_lossy(attr.key.as_ref()).to_string();
                                    let val = attr.unescape_value().unwrap_or_default().to_string();
                                    match key.as_str() {
                                        "city" => addr.city = Some(val),
                                        "countryDescription" => addr.country = Some(val),
                                        "zipCode" => addr.zip = Some(val),
                                        "region" => {}
                                        "place" => {}
                                        "countryIso2Code" => {}
                                        _ => {}
                                    }
                                }
                                ent.current_address = Some(addr);
                            }
                        }
                        "identification" => {
                            in_identification = true;
                            if let Some(ref mut ent) = current {
                                let mut doc = EuDocument::default();
                                for attr in e.attributes().flatten() {
                                    let key =
                                        String::from_utf8_lossy(attr.key.as_ref()).to_string();
                                    let val = attr.unescape_value().unwrap_or_default().to_string();
                                    match key.as_str() {
                                        "documentType" => doc.doc_type = Some(val),
                                        "number" => doc.number = Some(val),
                                        "countryDescription" => doc.country = Some(val),
                                        _ => {}
                                    }
                                }
                                ent.current_document = Some(doc);
                            }
                        }
                        "regulation" => {
                            if let Some(ref mut ent) = current {
                                for attr in e.attributes().flatten() {
                                    let key =
                                        String::from_utf8_lossy(attr.key.as_ref()).to_string();
                                    let val = attr.unescape_value().unwrap_or_default().to_string();
                                    if key == "programme" && ent.program.is_none() {
                                        ent.program = Some(val);
                                    }
                                }
                            }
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

                    match name.as_str() {
                        "sanctionEntity" => {
                            if let Some(ent) = current.take() {
                                let normalized = ent.into_normalized();
                                on_entity(normalized)?;
                                count += 1;
                            }
                            in_sanction_entity = false;
                        }
                        "nameAlias" => {
                            in_name_alias = false;
                            if let Some(ref mut ent) = current {
                                if let Some(alias) = ent.current_alias.take() {
                                    let alias_name = build_primary_name(
                                        Some(&alias.first_name),
                                        Some(&alias.last_name),
                                        Some(&alias.whole_name),
                                    );
                                    if !alias_name.is_empty() {
                                        ent.aliases.push(NormalizedAlias {
                                            alias_name,
                                            alias_type: None,
                                            quality: None,
                                        });
                                    }
                                }
                            }
                        }
                        "citizenship" => {
                            in_citizenship = false;
                            if let Some(ref mut ent) = current {
                                if !ent.current_nationality.is_empty() {
                                    ent.nationalities.push(ent.current_nationality.clone());
                                    ent.current_nationality.clear();
                                }
                            }
                        }
                        "birthdate" => {
                            in_birthdate = false;
                            if let Some(ref mut ent) = current {
                                if let Some(bd) = ent.current_birthdate.take() {
                                    ent.birth_dates.push(NormalizedBirthDate {
                                        birth_date: None,
                                        birth_year: bd.year,
                                        birth_place: bd.city,
                                        country: bd.country,
                                        is_circa: bd.circa,
                                    });
                                }
                            }
                        }
                        "address" => {
                            in_address = false;
                            if let Some(ref mut ent) = current {
                                if let Some(addr) = ent.current_address.take() {
                                    ent.addresses.push(NormalizedAddress {
                                        country: addr.country,
                                        city: addr.city,
                                        state: None,
                                        zip_code: addr.zip,
                                        address_line: None,
                                        raw_data: json!({}),
                                    });
                                }
                            }
                        }
                        "identification" => {
                            in_identification = false;
                            if let Some(ref mut ent) = current {
                                if let Some(doc) = ent.current_document.take() {
                                    if doc.number.is_some() {
                                        ent.documents.push(NormalizedDocument {
                                            doc_type: doc.doc_type,
                                            doc_number: doc.number,
                                            country: doc.country,
                                            raw_data: json!({}),
                                        });
                                    }
                                }
                            }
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

struct EuEntity {
    logical_id: String,
    eu_reference: String,
    un_id: String,
    entity_type: String,
    designation: Option<String>,
    title: Option<String>,
    gender: Option<String>,
    program: Option<String>,
    aliases: Vec<NormalizedAlias>,
    documents: Vec<NormalizedDocument>,
    addresses: Vec<NormalizedAddress>,
    nationalities: Vec<String>,
    birth_dates: Vec<NormalizedBirthDate>,
    current_alias: Option<EuAlias>,
    current_nationality: String,
    current_birthdate: Option<EuBirthDate>,
    current_address: Option<EuAddress>,
    current_document: Option<EuDocument>,
}

impl EuEntity {
    fn new() -> Self {
        Self {
            logical_id: String::new(),
            eu_reference: String::new(),
            un_id: String::new(),
            entity_type: "entity".into(),
            designation: None,
            title: None,
            gender: None,
            program: None,
            aliases: vec![],
            documents: vec![],
            addresses: vec![],
            nationalities: vec![],
            birth_dates: vec![],
            current_alias: None,
            current_nationality: String::new(),
            current_birthdate: None,
            current_address: None,
            current_document: None,
        }
    }

    fn into_normalized(self) -> NormalizedEntity {
        // Primary name = first alias wholeName or first alias built name
        let primary_name = self
            .aliases
            .first()
            .map(|a| a.alias_name.clone())
            .unwrap_or_default();

        NormalizedEntity {
            source: "eu".into(),
            external_id: self.logical_id,
            entity_type: self.entity_type,
            primary_name,
            first_name: None,
            last_name: None,
            title: self.title,
            designation: self.designation,
            gender: self.gender,
            listed_on: None,
            last_updated: None,
            comments: None,
            reference_number: Some(self.eu_reference).filter(|s| !s.is_empty()),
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

#[derive(Default)]
struct EuAlias {
    first_name: String,
    last_name: String,
    whole_name: String,
    function: Option<String>,
}

#[derive(Default)]
struct EuBirthDate {
    year: Option<i32>,
    city: Option<String>,
    country: Option<String>,
    circa: bool,
}

#[derive(Default)]
struct EuAddress {
    country: Option<String>,
    city: Option<String>,
    zip: Option<String>,
}

#[derive(Default)]
struct EuDocument {
    doc_type: Option<String>,
    number: Option<String>,
    country: Option<String>,
}
