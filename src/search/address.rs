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
/// Address matching module for sanctions screening.
/// Provides:
/// - Country code normalization (ISO 3166-1 alpha-2)
/// - City name transliteration (Cyrillic/Arabic → Latin)
/// - Geohash-based proximity scoring
/// - Multi-field address comparison

/// Normalize a country name or code to ISO 3166-1 alpha-2.
/// Handles common variants: "Russia" → "RU", "United Kingdom" → "GB", etc.
pub fn normalize_country(input: &str) -> String {
    let lower = input.trim().to_lowercase();
    if lower.is_empty() {
        return String::new();
    }

    // Already alpha-2 (2 letters)
    if lower.len() == 2 && lower.chars().all(|c| c.is_ascii_alphabetic()) {
        return lower.to_uppercase();
    }

    // Lookup
    country_lookup(&lower).map(|s| s.to_string()).unwrap_or(lower)
}

/// Match-based country name → ISO 3166-1 alpha-2 lookup.
fn country_lookup(lower: &str) -> Option<&'static str> {
    match lower {
        "russia" | "russian federation" | "россия" => Some("RU"),
        "united kingdom" | "uk" | "great britain" => Some("GB"),
        "united states" | "usa" | "us" | "america" => Some("US"),
        "venezuela" | "venezuela, bolivarian republic of" => Some("VE"),
        "iran" | "iran, islamic republic of" => Some("IR"),
        "north korea" | "democratic people's republic of korea" | "dprk" | "korea, democratic people's republic of" => Some("KP"),
        "syria" | "syrian arab republic" => Some("SY"),
        "cuba" => Some("CU"),
        "belarus" => Some("BY"),
        "myanmar" | "burma" => Some("MM"),
        "china" | "people's republic of china" => Some("CN"),
        "afghanistan" => Some("AF"),
        "iraq" => Some("IQ"),
        "libya" => Some("LY"),
        "sudan" => Some("SD"),
        "south sudan" => Some("SS"),
        "yemen" => Some("YE"),
        "somalia" => Some("SO"),
        "zimbabwe" => Some("ZW"),
        "turkey" | "türkiye" => Some("TR"),
        "germany" => Some("DE"),
        "france" => Some("FR"),
        "spain" => Some("ES"),
        "italy" => Some("IT"),
        "netherlands" | "dutch" => Some("NL"),
        "switzerland" => Some("CH"),
        "canada" => Some("CA"),
        "australia" => Some("AU"),
        "japan" => Some("JP"),
        "india" => Some("IN"),
        "pakistan" => Some("PK"),
        "saudi arabia" => Some("SA"),
        "uae" | "united arab emirates" => Some("AE"),
        "qatar" => Some("QA"),
        "kuwait" => Some("KW"),
        "bahrain" => Some("BH"),
        "oman" => Some("OM"),
        "lebanon" => Some("LB"),
        "jordan" => Some("JO"),
        "egypt" => Some("EG"),
        "algeria" => Some("DZ"),
        "tunisia" => Some("TN"),
        "morocco" => Some("MA"),
        "nigeria" => Some("NG"),
        "ethiopia" => Some("ET"),
        "kenya" => Some("KE"),
        "south africa" => Some("ZA"),
        "brazil" => Some("BR"),
        "mexico" => Some("MX"),
        "colombia" => Some("CO"),
        "peru" => Some("PE"),
        "argentina" => Some("AR"),
        "chile" => Some("CL"),
        "ukraine" => Some("UA"),
        "poland" => Some("PL"),
        "romania" => Some("RO"),
        "czech republic" | "czechia" => Some("CZ"),
        "slovakia" => Some("SK"),
        "hungary" => Some("HU"),
        "bulgaria" => Some("BG"),
        "serbia" => Some("RS"),
        "croatia" => Some("HR"),
        "slovenia" => Some("SI"),
        "estonia" => Some("EE"),
        "latvia" => Some("LV"),
        "lithuania" => Some("LT"),
        "finland" => Some("FI"),
        "sweden" => Some("SE"),
        "norway" => Some("NO"),
        "denmark" => Some("DK"),
        "iceland" => Some("IS"),
        "ireland" => Some("IE"),
        "portugal" => Some("PT"),
        "greece" => Some("GR"),
        "cyprus" => Some("CY"),
        "malta" => Some("MT"),
        "luxembourg" => Some("LU"),
        "belgium" => Some("BE"),
        "austria" => Some("AT"),
        "cambodia" => Some("KH"),
        "vietnam" => Some("VN"),
        "thailand" => Some("TH"),
        "malaysia" => Some("MY"),
        "singapore" => Some("SG"),
        "indonesia" => Some("ID"),
        "philippines" => Some("PH"),
        "bangladesh" => Some("BD"),
        "sri lanka" => Some("LK"),
        "nepal" => Some("NP"),
        "kazakhstan" => Some("KZ"),
        "uzbekistan" => Some("UZ"),
        "turkmenistan" => Some("TM"),
        "tajikistan" => Some("TJ"),
        "kyrgyzstan" => Some("KG"),
        "mongolia" => Some("MN"),
        "taiwan" => Some("TW"),
        _ => None,
    }
}

/// Transliterate non-Latin text to Latin script.
/// Handles Cyrillic and Arabic basic transliteration.
pub fn transliterate(text: &str) -> String {
    let mut result = String::with_capacity(text.len() * 2);
    for c in text.chars() {
        if let Some(replacement) = cyrillic_lookup(c) {
            result.push_str(replacement);
        } else if let Some(replacement) = arabic_lookup(c) {
            result.push_str(replacement);
        } else {
            result.push(c);
        }
    }
    result
}

/// Match-based Cyrillic → Latin transliteration (GOST 7.79-2000 System B).
fn cyrillic_lookup(c: char) -> Option<&'static str> {
    match c {
        'а' => Some("a"), 'б' => Some("b"), 'в' => Some("v"),
        'г' => Some("g"), 'д' => Some("d"), 'е' => Some("e"),
        'ё' => Some("e"), 'ж' => Some("zh"), 'з' => Some("z"),
        'и' => Some("i"), 'й' => Some("y"), 'к' => Some("k"),
        'л' => Some("l"), 'м' => Some("m"), 'н' => Some("n"),
        'о' => Some("o"), 'п' => Some("p"), 'р' => Some("r"),
        'с' => Some("s"), 'т' => Some("t"), 'у' => Some("u"),
        'ф' => Some("f"), 'х' => Some("kh"), 'ц' => Some("ts"),
        'ч' => Some("ch"), 'ш' => Some("sh"), 'щ' => Some("shch"),
        'ъ' => Some(""), 'ы' => Some("y"), 'ь' => Some(""),
        'э' => Some("e"), 'ю' => Some("yu"), 'я' => Some("ya"),
        'А' => Some("A"), 'Б' => Some("B"), 'В' => Some("V"),
        'Г' => Some("G"), 'Д' => Some("D"), 'Е' => Some("E"),
        'Ё' => Some("E"), 'Ж' => Some("Zh"), 'З' => Some("Z"),
        'И' => Some("I"), 'Й' => Some("Y"), 'К' => Some("K"),
        'Л' => Some("L"), 'М' => Some("M"), 'Н' => Some("N"),
        'О' => Some("O"), 'П' => Some("P"), 'Р' => Some("R"),
        'С' => Some("S"), 'Т' => Some("T"), 'У' => Some("U"),
        'Ф' => Some("F"), 'Х' => Some("Kh"), 'Ц' => Some("Ts"),
        'Ч' => Some("Ch"), 'Ш' => Some("Sh"), 'Щ' => Some("Shch"),
        'Ъ' => Some(""), 'Ы' => Some("Y"), 'Ь' => Some(""),
        'Э' => Some("E"), 'Ю' => Some("Yu"), 'Я' => Some("Ya"),
        _ => None,
    }
}

/// Match-based Arabic → Latin transliteration (basic).
fn arabic_lookup(c: char) -> Option<&'static str> {
    match c {
        'ا' => Some("a"), 'ب' => Some("b"), 'ت' => Some("t"),
        'ث' => Some("th"), 'ج' => Some("j"), 'ح' => Some("h"),
        'خ' => Some("kh"), 'د' => Some("d"), 'ذ' => Some("dh"),
        'ر' => Some("r"), 'ز' => Some("z"), 'س' => Some("s"),
        'ش' => Some("sh"), 'ص' => Some("s"), 'ض' => Some("d"),
        'ط' => Some("t"), 'ظ' => Some("z"), 'ع' => Some("a"),
        'غ' => Some("gh"), 'ف' => Some("f"), 'ق' => Some("q"),
        'ك' => Some("k"), 'ل' => Some("l"), 'م' => Some("m"),
        'ن' => Some("n"), 'ه' => Some("h"), 'و' => Some("w"),
        'ي' => Some("y"), 'ى' => Some("a"), 'ة' => Some("h"),
        'ء' => Some("'"),
        _ => None,
    }
}

/// Compute a simple geohash for lat/lon coordinates.
/// Uses a simplified geohash algorithm (base32 encoding).
#[allow(dead_code)]
pub fn geohash(lat: f64, lon: f64, precision: usize) -> String {
    const BASE32: &[u8] = b"0123456789bcdefghjkmnpqrstuvwxyz";

    let mut lat_range = (-90.0_f64, 90.0_f64);
    let mut lon_range = (-180.0_f64, 180.0_f64);
    let mut hash = String::new();
    let mut bit = 0;
    let mut idx: u8 = 0;
    let mut even = true;

    while hash.len() < precision {
        if even {
            let mid = (lon_range.0 + lon_range.1) / 2.0;
            if lon >= mid {
                idx = (idx << 1) | 1;
                lon_range.0 = mid;
            } else {
                idx <<= 1;
                lon_range.1 = mid;
            }
        } else {
            let mid = (lat_range.0 + lat_range.1) / 2.0;
            if lat >= mid {
                idx = (idx << 1) | 1;
                lat_range.0 = mid;
            } else {
                idx <<= 1;
                lat_range.1 = mid;
            }
        }

        even = !even;
        bit += 1;

        if bit == 5 {
            hash.push(BASE32[idx as usize] as char);
            bit = 0;
            idx = 0;
        }
    }

    hash
}

/// Compute geohash prefix similarity (0.0–1.0).
/// Returns the ratio of matching prefix characters.
#[allow(dead_code)]
pub fn geohash_similarity(a: &str, b: &str) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }

    let mut matching = 0usize;
    for (ca, cb) in a.chars().zip(b.chars()) {
        if ca == cb {
            matching += 1;
        } else {
            break;
        }
    }

    // Each matching character ≈ doubles precision
    // 4 matching chars ≈ 20km accuracy, 6 chars ≈ 600m
    let max_len = a.len().min(b.len()).max(1);
    matching as f64 / max_len as f64
}

/// Compare two addresses and return a similarity score (0.0–1.0).
/// Compares country, city, and address line with transliteration support.
#[allow(dead_code)]
pub fn compare_addresses(
    query_country: &str,
    query_city: &str,
    query_line: &str,
    entity_country: &str,
    entity_city: &str,
    entity_line: &str,
) -> f64 {
    let mut score = 0.0_f64;
    let mut fields = 0;

    // Country comparison (exact match after normalization)
    let q_country = normalize_country(query_country);
    let e_country = normalize_country(entity_country);

    if !q_country.is_empty() && !e_country.is_empty() {
        if q_country == e_country {
            score += 1.0;
        } else {
            // Partial: same region prefix (e.g. first char of alpha-2)
            return 0.0; // Different country = no address match
        }
        fields += 1;
    }

    // City comparison with transliteration
    if !query_city.is_empty() && !entity_city.is_empty() {
        let q_city = transliterate(&query_city.to_lowercase());
        let e_city = transliterate(&entity_city.to_lowercase());

        let city_sim = super::jaro_winkler::jw_similarity(&q_city, &e_city);
        if city_sim > 0.7 {
            score += city_sim;
        }
        fields += 1;
    }

    // Address line comparison with token-based matching
    if !query_line.is_empty() && !entity_line.is_empty() {
        let q_line = transliterate(&query_line.to_lowercase());
        let e_line = transliterate(&entity_line.to_lowercase());

        let q_tokens: Vec<&str> = q_line.split_whitespace().collect();
        let e_tokens: Vec<&str> = e_line.split_whitespace().collect();

        if !q_tokens.is_empty() && !e_tokens.is_empty() {
            let line_score = super::jaro_winkler::best_pair_combination(
                &q_tokens.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
                &e_tokens.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            );
            if line_score > 0.5 {
                score += line_score;
            }
        }
        fields += 1;
    }

    if fields > 0 {
        score / fields as f64
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normalize_country() {
        assert_eq!(normalize_country("Russia"), "RU");
        assert_eq!(normalize_country("ru"), "RU");
        assert_eq!(normalize_country("United Kingdom"), "GB");
        assert_eq!(normalize_country("Venezuela"), "VE");
        assert_eq!(normalize_country("north korea"), "KP");
        assert_eq!(normalize_country(""), "");
    }

    #[test]
    fn test_transliterate_cyrillic() {
        assert_eq!(transliterate("Москва"), "Moskva");
        assert_eq!(transliterate("Санкт-Петербург"), "Sankt-Peterburg");
        assert_eq!(transliterate("Киев"), "Kiev");
    }

    #[test]
    fn test_transliterate_arabic() {
        assert_eq!(transliterate("دمشق"), "dmshq");
        assert_eq!(transliterate("بغداد"), "bghdad");
    }

    #[test]
    fn test_transliterate_latin_passthrough() {
        assert_eq!(transliterate("London"), "London");
        assert_eq!(transliterate("New York"), "New York");
    }

    #[test]
    fn test_geohash() {
        let h = geohash(51.5074, -0.1278, 6);
        assert_eq!(h.len(), 6);
        assert!(h.starts_with("gcp"));
    }

    #[test]
    fn test_geohash_similarity() {
        let a = geohash(51.5074, -0.1278, 8); // London
        let b = geohash(51.5074, -0.1278, 8); // London (same)
        assert!((geohash_similarity(&a, &b) - 1.0).abs() < 0.001);

        let c = geohash(48.8566, 2.3522, 8); // Paris
        assert!(geohash_similarity(&a, &c) < 0.5);
    }

    #[test]
    fn test_compare_addresses_same() {
        let score = compare_addresses("RU", "Moscow", "Tverskaya 1", "Russia", "Москва", "Тверская 1");
        assert!(score > 0.7);
    }

    #[test]
    fn test_compare_addresses_different_country() {
        let score = compare_addresses("RU", "Moscow", "", "US", "New York", "");
        assert_eq!(score, 0.0);
    }
}
