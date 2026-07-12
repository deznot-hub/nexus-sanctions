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

use serde_json::Value;

/// Normalized entity — unified representation from all three sources.
pub struct NormalizedEntity {
    pub source: String,         // "ofac", "eu", "un"
    pub external_id: String,
    pub entity_type: String,    // "individual", "entity", "vessel", "aircraft"
    pub primary_name: String,
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub title: Option<String>,
    pub designation: Option<String>,
    pub gender: Option<String>,
    pub listed_on: Option<chrono::NaiveDate>,
    pub last_updated: Option<chrono::NaiveDate>,
    pub comments: Option<String>,
    pub reference_number: Option<String>,
    pub program: Option<String>,
    pub aliases: Vec<NormalizedAlias>,
    pub documents: Vec<NormalizedDocument>,
    pub addresses: Vec<NormalizedAddress>,
    pub nationalities: Vec<String>,
    pub birth_dates: Vec<NormalizedBirthDate>,
    pub raw_data: Value,
}

pub struct NormalizedAlias {
    pub alias_name: String,
    pub alias_type: Option<String>,
    pub quality: Option<String>,
}

pub struct NormalizedDocument {
    pub doc_type: Option<String>,
    pub doc_number: Option<String>,
    pub country: Option<String>,
    pub raw_data: Value,
}

pub struct NormalizedAddress {
    pub country: Option<String>,
    pub city: Option<String>,
    pub state: Option<String>,
    pub zip_code: Option<String>,
    pub address_line: Option<String>,
    pub raw_data: Value,
}

pub struct NormalizedBirthDate {
    pub birth_date: Option<chrono::NaiveDate>,
    pub birth_year: Option<i32>,
    pub birth_place: Option<String>,
    pub country: Option<String>,
    pub is_circa: bool,
}

/// Normalize a name for consistent storage and matching.
/// - Lowercase + trim
/// - Remove punctuation
/// - Collapse multiple spaces
/// - Remove common titles (Mr, Mrs, Dr, etc.)
pub fn normalize_name(input: &str) -> String {
    let titles = [
        "mr", "mrs", "ms", "dr", "prof", "sir", "lord", "lady",
        "sheikh", "shaykh", "hajji", "haji",
    ];

    let mut result: String = input
        .to_lowercase()
        .trim()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c.is_whitespace() {
                c
            } else {
                ' '
            }
        })
        .collect();

    // Collapse multiple spaces
    while result.contains("  ") {
        result = result.replace("  ", " ");
    }

    // Remove titles from the beginning
    let words: Vec<&str> = result.split_whitespace().collect();
    if !words.is_empty() && titles.contains(&words[0]) {
        result = words[1..].join(" ");
    }

    result.trim().to_string()
}

/// Build a primary name from first + last name components.
pub fn build_primary_name(first: Option<&str>, last: Option<&str>, whole: Option<&str>) -> String {
    if let Some(w) = whole {
        if !w.trim().is_empty() {
            return w.trim().to_string();
        }
    }
    let f = first.unwrap_or("").trim();
    let l = last.unwrap_or("").trim();
    match (f.is_empty(), l.is_empty()) {
        (true, true) => String::new(),
        (true, false) => l.to_string(),
        (false, true) => f.to_string(),
        (false, false) => format!("{} {}", f, l),
    }
}
