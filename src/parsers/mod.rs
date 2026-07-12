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

pub mod eu;
pub mod fincen_311;
pub mod ofac;
pub mod non_sdn;
pub mod opensanctions;
pub mod un;
pub mod uk_csl;
pub mod us_csl;

use anyhow::Result;
use async_trait::async_trait;
use std::path::Path;

use crate::normalizer::NormalizedEntity;

#[async_trait]
pub trait SanctionParser: Send + Sync {
    /// Source name: "ofac", "eu", "un", "uk_csl", "us_csl", "non_sdn", "fincen_311"
    #[allow(dead_code)]
    fn source(&self) -> &'static str;

    /// Stream-parse XML/CSV/JSON file, calling `on_entity` for each entity.
    /// Returns total entity count.
    async fn parse_file(
        &self,
        path: &Path,
        on_entity: &mut (dyn FnMut(NormalizedEntity) -> Result<()> + Send),
    ) -> Result<usize>;
}

/// Factory: return the correct parser for a source name.
pub fn get_parser(source: &str) -> Box<dyn SanctionParser> {
    match source {
        "ofac" => Box::new(ofac::OfacParser),
        "eu" => Box::new(eu::EuParser),
        "un" => Box::new(un::UnParser),
        "uk_csl" => Box::new(uk_csl::UkCslParser),
        "us_csl" => Box::new(us_csl::UsCslParser),
        "non_sdn" => Box::new(non_sdn::NonSdnParser),
        "fincen_311" => Box::new(fincen_311::FinCen311Parser),
        "opensanctions" => Box::new(opensanctions::OpenSanctionsParser),
        _ => panic!("unknown parser source: {}", source),
    }
}
