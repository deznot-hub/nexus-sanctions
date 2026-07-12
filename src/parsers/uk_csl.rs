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
use quick_xml::events::Event;
use quick_xml::Reader;
use std::path::Path;
use std::io::BufReader;
use std::fs::File;

use crate::normalizer::{NormalizedEntity, NormalizedAlias, NormalizedAddress, NormalizedDocument};
use crate::parsers::SanctionParser;

pub struct UkCslParser;

#[async_trait]
impl SanctionParser for UkCslParser {
    fn source(&self) -> &'static str {
        "uk_csl"
    }

    async fn parse_file(
        &self,
        path: &Path,
        on_entity: &mut (dyn FnMut(NormalizedEntity) -> Result<()> + Send),
    ) -> Result<usize> {
        let file = File::open(path)?;
        let mut reader = Reader::from_reader(BufReader::new(file));
        reader.config_mut().trim_text(true);

        let mut buf = Vec::new();
        let mut count = 0usize;

        // FCDO UK Sanctions List XML: <Designations><Designation>...
        //   <UniqueID/>, <IndividualEntityShip/>, <RegimeName/>, <OtherInformation/>
        //   <Names><Name><Name6/><NameType/></Name></Names>
        //   <Addresses><Address><AddressLine1/><AddressLine6/><AddressCountry/></Address></Addresses>
        //   <DOBs><DOB/></DOBs>, <PassportDetails><Passport><PassportNumber/></Passport></PassportDetails>
        //   <NationalIdentifierDetails><NationalIdentifier><NationalIdentifierNumber/></NationalIdentifier></NationalIdentifierDetails>
        //   <Nationalities><Nationality/></Nationalities>
        let mut current_entity: Option<EntityBuilder> = None;
        let mut current_text = String::new();
        let mut in_name = false;
        let mut in_address = false;
        let mut in_passport = false;
        let mut in_national_identifier = false;
        let mut in_dob = false;

        loop {
            match reader.read_event_into(&mut buf) {
                Ok(Event::Start(e)) => {
                    let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                    current_text.clear();

                    match name.as_str() {
                        "Designation" => {
                            current_entity = Some(EntityBuilder::new());
                        }
                        "Name" => {
                            in_name = true;
                            if let Some(ref mut eb) = current_entity {
                                eb.start_alias();
                            }
                        }
                        "Address" => {
                            in_address = true;
                            if let Some(ref mut eb) = current_entity {
                                eb.start_address();
                            }
                        }
                        "Passport" => {
                            in_passport = true;
                            if let Some(ref mut eb) = current_entity {
                                eb.start_document();
                            }
                        }
                        "NationalIdentifier" => {
                            in_national_identifier = true;
                            if let Some(ref mut eb) = current_entity {
                                eb.start_document();
                            }
                        }
                        "DOB" => {
                            in_dob = true;
                        }
                        _ => {}
                    }
                }
                Ok(Event::Text(e)) => {
                    current_text.push_str(&e.unescape()?);
                }
                Ok(Event::End(e)) => {
                    let name = String::from_utf8_lossy(e.name().as_ref()).to_string();

                    if let Some(ref mut eb) = current_entity {
                        match name.as_str() {
                            "UniqueID" => {
                                eb.external_id = current_text.trim().to_string();
                            }
                            "IndividualEntityShip" => {
                                eb.entity_type = map_uk_type(current_text.trim());
                            }
                            "RegimeName" => {
                                eb.regime = Some(current_text.trim().to_string());
                            }
                            "OtherInformation" => {
                                let info = current_text.trim();
                                if !info.is_empty() {
                                    eb.comments = Some(info.to_string());
                                }
                            }
                            "DateDesignated" => {
                                eb.listed_on = parse_uk_date(current_text.trim());
                            }
                            "LastUpdated" => {
                                eb.last_updated = parse_uk_date(current_text.trim());
                            }
                            "Name6" if in_name => {
                                eb.set_alias_name(current_text.trim());
                            }
                            "NameType" if in_name => {
                                eb.set_alias_type(current_text.trim());
                            }
                            "Name" => {
                                in_name = false;
                                eb.flush_alias();
                            }
                            "AddressLine1" if in_address => {
                                eb.set_address_line(current_text.trim());
                            }
                            "AddressLine2" if in_address => {
                                eb.append_address_line(current_text.trim());
                            }
                            "AddressLine3" if in_address => {
                                eb.append_address_line(current_text.trim());
                            }
                            "AddressLine5" if in_address => {
                                eb.set_address_city(current_text.trim());
                            }
                            "AddressLine6" if in_address => {
                                eb.set_address_region(current_text.trim());
                            }
                            "AddressCountry" if in_address => {
                                eb.set_address_country(current_text.trim());
                            }
                            "Address" => {
                                in_address = false;
                                eb.flush_address();
                            }
                            "DOB" => {
                                if in_dob {
                                    eb.add_dob(current_text.trim());
                                }
                                in_dob = false;
                            }
                            "PassportNumber" if in_passport => {
                                eb.set_doc_number(current_text.trim());
                                eb.set_doc_type("passport");
                            }
                            "Passport" => {
                                in_passport = false;
                                eb.flush_document();
                            }
                            "NationalIdentifierNumber" if in_national_identifier => {
                                eb.set_doc_number(current_text.trim());
                                eb.set_doc_type("national_id");
                            }
                            "NationalIdentifier" => {
                                in_national_identifier = false;
                                eb.flush_document();
                            }
                            "Nationality" => {
                                let nat = current_text.trim();
                                if !nat.is_empty() {
                                    eb.nationalities.push(nat.to_string());
                                }
                            }
                            "Designation" => {
                                let eb_taken = std::mem::take(eb);
                                let entity = eb_taken.build();
                                on_entity(entity)?;
                                count += 1;
                                current_entity = None;
                            }
                            _ => {}
                        }
                    }
                }
                Ok(Event::Eof) => break,
                Err(e) => return Err(anyhow::anyhow!("XML parse error: {}", e)),
                _ => {}
            }
            buf.clear();
        }

        Ok(count)
    }
}

fn map_uk_type(t: &str) -> String {
    match t.to_lowercase().as_str() {
        "individual" | "person" => "individual".into(),
        "entity" | "organisation" | "organization" => "entity".into(),
        "vessel" | "ship" => "vessel".into(),
        "aircraft" | "plane" => "aircraft".into(),
        _ => "entity".into(),
    }
}

fn parse_uk_date(s: &str) -> Option<chrono::NaiveDate> {
    let parts: Vec<&str> = s.split('/').collect();
    if parts.len() == 3 {
        let day: u32 = parts[0].parse().ok()?;
        let month: u32 = parts[1].parse().ok()?;
        let year: i32 = parts[2].parse().ok()?;
        return chrono::NaiveDate::from_ymd_opt(year, month, day);
    }
    None
}

struct EntityBuilder {
    external_id: String,
    entity_type: String,
    comments: Option<String>,
    regime: Option<String>,
    listed_on: Option<chrono::NaiveDate>,
    last_updated: Option<chrono::NaiveDate>,
    aliases: Vec<NormalizedAlias>,
    addresses: Vec<NormalizedAddress>,
    documents: Vec<NormalizedDocument>,
    nationalities: Vec<String>,
    birth_dates: Vec<crate::normalizer::NormalizedBirthDate>,
    current_alias_name: Option<String>,
    current_alias_type: Option<String>,
    current_addr_line: Option<String>,
    current_addr_city: Option<String>,
    current_addr_region: Option<String>,
    current_addr_country: Option<String>,
    current_doc_number: Option<String>,
    current_doc_type: Option<String>,
}

impl Default for EntityBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl EntityBuilder {
    fn new() -> Self {
        Self {
            external_id: String::new(),
            entity_type: "entity".into(),
            comments: None,
            regime: None,
            listed_on: None,
            last_updated: None,
            aliases: vec![],
            addresses: vec![],
            documents: vec![],
            nationalities: vec![],
            birth_dates: vec![],
            current_alias_name: None,
            current_alias_type: None,
            current_addr_line: None,
            current_addr_city: None,
            current_addr_region: None,
            current_addr_country: None,
            current_doc_number: None,
            current_doc_type: None,
        }
    }

    fn start_alias(&mut self) {
        self.current_alias_name = None;
        self.current_alias_type = None;
    }

    fn flush_alias(&mut self) {
        if let Some(name) = self.current_alias_name.take() {
            if !name.is_empty() {
                self.aliases.push(NormalizedAlias {
                    alias_name: name,
                    alias_type: self.current_alias_type.take(),
                    quality: None,
                });
            }
        }
    }

    fn set_alias_name(&mut self, name: &str) {
        self.current_alias_name = Some(name.to_string());
    }

    fn set_alias_type(&mut self, t: &str) {
        self.current_alias_type = Some(t.to_string());
    }

    fn start_address(&mut self) {
        self.current_addr_line = None;
        self.current_addr_city = None;
        self.current_addr_region = None;
        self.current_addr_country = None;
    }

    fn flush_address(&mut self) {
        let line = self.current_addr_line.take();
        let city = self.current_addr_city.take();
        let region = self.current_addr_region.take();
        let country = self.current_addr_country.take();
        if line.is_some() || city.is_some() || country.is_some() {
            self.addresses.push(NormalizedAddress {
                address_line: line,
                city,
                state: region,
                country,
                zip_code: None,
                raw_data: serde_json::json!({}),
            });
        }
    }

    fn set_address_line(&mut self, v: &str) {
        self.current_addr_line = Some(v.to_string());
    }

    fn append_address_line(&mut self, v: &str) {
        if v.is_empty() { return; }
        let current = self.current_addr_line.take().unwrap_or_default();
        if current.is_empty() {
            self.current_addr_line = Some(v.to_string());
        } else {
            self.current_addr_line = Some(format!("{}, {}", current, v));
        }
    }

    fn set_address_city(&mut self, v: &str) {
        self.current_addr_city = Some(v.to_string());
    }

    fn set_address_region(&mut self, v: &str) {
        self.current_addr_region = Some(v.to_string());
    }

    fn set_address_country(&mut self, v: &str) {
        self.current_addr_country = Some(v.to_string());
    }

    fn start_document(&mut self) {
        self.current_doc_number = None;
        self.current_doc_type = None;
    }

    fn set_doc_number(&mut self, v: &str) {
        self.current_doc_number = Some(v.to_string());
    }

    fn set_doc_type(&mut self, v: &str) {
        self.current_doc_type = Some(v.to_string());
    }

    fn flush_document(&mut self) {
        if let Some(number) = self.current_doc_number.take() {
            if !number.is_empty() {
                self.documents.push(NormalizedDocument {
                    doc_type: self.current_doc_type.take(),
                    doc_number: Some(number),
                    country: None,
                    raw_data: serde_json::json!({}),
                });
            }
        }
    }

    fn add_dob(&mut self, dob_str: &str) {
        let parts: Vec<&str> = dob_str.split('/').collect();
        if parts.len() == 3 {
            let day: u32 = parts[0].trim_start_matches("dd").parse().unwrap_or(1);
            let month: u32 = parts[1].trim_start_matches("mm").parse().unwrap_or(1);
            let year: i32 = parts[2].parse().unwrap_or(0);
            if year > 0 {
                let date = chrono::NaiveDate::from_ymd_opt(year, month, day);
                self.birth_dates.push(crate::normalizer::NormalizedBirthDate {
                    birth_date: date,
                    birth_year: Some(year),
                    birth_place: None,
                    country: None,
                    is_circa: day == 1 && month == 1,
                });
            }
        }
    }

    fn build(self) -> NormalizedEntity {
        let primary_name = self.aliases.first()
            .map(|a| a.alias_name.clone())
            .unwrap_or_default();

        let mut aliases = self.aliases;
        if !aliases.is_empty() {
            aliases.remove(0);
        }

        NormalizedEntity {
            source: "uk_csl".into(),
            external_id: self.external_id,
            entity_type: self.entity_type,
            primary_name,
            first_name: None,
            last_name: None,
            title: None,
            designation: None,
            gender: None,
            listed_on: self.listed_on,
            last_updated: self.last_updated,
            comments: self.comments,
            reference_number: None,
            program: self.regime.or(Some("UK OFSI Consolidated List".into())),
            aliases,
            documents: self.documents,
            addresses: self.addresses,
            nationalities: self.nationalities,
            birth_dates: self.birth_dates,
            raw_data: serde_json::json!({}),
        }
    }
}
