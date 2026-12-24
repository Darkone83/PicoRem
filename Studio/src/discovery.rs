//! Desktop-only catalog discovery. A related model is a candidate, never a
//! claim that its IR signals are interchangeable with the requested model.
use crate::catalog::Model;

pub const PAGE: usize = 100;
/// Library display scope. BLE entries are saved HID hosts; ordinary catalog
/// entries retain their source data and original command types.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Transport {
    #[default]
    Any,
    Infrared,
    Bluetooth,
    Mqtt,
}
pub fn is_hid_catalog(source: &str, category: &str) -> bool {
    source.eq_ignore_ascii_case(crate::ble_hid::SOURCE)
        || source.split_once(':').is_some_and(|(prefix, s)| prefix.eq_ignore_ascii_case("local-studio") && s.eq_ignore_ascii_case(crate::ble_hid::SOURCE))
        || category.eq_ignore_ascii_case("BLE HID")
}
pub fn is_mqtt_catalog(source: &str, category: &str) -> bool {
    source.eq_ignore_ascii_case(crate::mqtt::SOURCE)
        || source.split_once(':').is_some_and(|(prefix,s)| prefix.eq_ignore_ascii_case("local-studio") && s.eq_ignore_ascii_case(crate::mqtt::SOURCE))
        || category.eq_ignore_ascii_case(crate::mqtt::CATEGORY)
}
pub fn is_network_catalog(source: &str, category: &str) -> bool {
    is_hid_catalog(source,category) || is_mqtt_catalog(source,category)
}
impl Transport {
    pub fn accepts(self, source: &str, category: &str) -> bool {
        match self {
            Self::Any => true,
            Self::Infrared => !is_network_catalog(source, category),
            Self::Bluetooth => is_hid_catalog(source, category),
            Self::Mqtt => is_mqtt_catalog(source, category),
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Search {
    pub transport: Transport,
    pub query: String,
    pub category: String,
    pub brand: String,
    pub source: String,
    pub collapse: bool,
    pub related: bool,
    pub offset: usize,
}

pub fn normalized(s: &str) -> String {
    s.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}
pub fn clean(s: &str) -> String {
    s.replace('_', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
pub fn category(s: &str) -> String {
    let s = clean(s);
    match s.to_lowercase().as_str() {
        "tv" | "tvs" | "television" | "televisions" => "TVs",
        "projector" | "projectors" => "Projectors",
        "soundbar" | "soundbars" | "sound bar" | "sound bars" => "SoundBars",
        "av receiver" | "av receivers" => "AV Receivers",
        "receiver" | "receivers" => "Receivers",
        "processor" | "processors" => "Processors",
        "blu ray" | "blu-ray" => "Blu-ray",
        "dvd" | "dvd player" | "dvd players" => "DVD",
        "game console" | "game consoles" => "Game Consoles",
        "air conditioner" | "air conditioners" | "climate" => "Air Conditioners",
        "media player" | "media players" => "Media Players",
        "fan" | "fans" => "Fans",
        "vcr" | "vcrs" => "VCRs",
        "cd" | "cd player" | "cd players" => "CD",
        _ => return if s.is_empty() { "Imported".into() } else { s },
    }
    .into()
}

pub fn family(query: &str, manufacturer: &str) -> Option<(String, String)> {
    let mut key = normalized(query);
    let mut brand = manufacturer.trim().to_owned();
    let b = normalized(&brand);
    if !b.is_empty() && key.starts_with(&b) {
        key = key[b.len()..].into();
    }
    for maker in ["Hisense", "Samsung", "Apple", "Vizio"] {
        let m = normalized(maker);
        if key.starts_with(&m) {
            if !b.is_empty() && !m.contains(&b) && !b.contains(&m) {
                return None;
            }
            key = key[m.len()..].into();
            brand = maker.into();
            break;
        }
    }
    let b = normalized(&brand);
    let permits = |maker: &str| b.is_empty() || normalized(maker).contains(&b);
    if permits("Hisense")
        && ["43", "50", "55", "65", "75"]
            .iter()
            .any(|n| key == format!("{n}a6h"))
    {
        return Some(("Hisense".into(), "A6H".into()));
    }
    if permits("Samsung")
        && ["43", "50", "55", "58", "65", "70", "75", "82", "85"]
            .iter()
            .any(|n| {
                let prefix = format!("un{n}tu7000");
                key.strip_prefix(&prefix)
                    .is_some_and(|suffix| ["", "b", "f", "bxza", "fxza", "xza"].contains(&suffix))
            })
    {
        return Some(("Samsung".into(), "TU7000".into()));
    }
    if permits("Apple")
        && [
            "a1625",
            "tvhd",
            "appletvhd",
            "tv4thgen",
            "tv4thgeneration",
            "appletv4thgen",
            "appletv4thgeneration",
        ]
        .contains(&key.as_str())
    {
        return Some(("Apple".into(), "Apple TV".into()));
    }
    // Only known regional suffixes, on a model-like token containing digits.
    let q = query.trim();
    let lower = q.to_ascii_lowercase();
    for suffix in ["bxza", "fxza", "xza", "xxu", "xxa", "xzc"] {
        if lower.ends_with(suffix) {
            let short = q[..q.len() - suffix.len()].trim_end_matches(['-', '_', ' ', '*']);
            if normalized(short).len() >= 4 && short.bytes().any(|c| c.is_ascii_digit()) {
                return Some((brand, short.into()));
            }
        }
    }
    None
}

pub fn source_label(source: &str) -> String {
    if is_mqtt_catalog(source, "") { return "MQTT · user-defined".into(); }
    if is_hid_catalog(source, "") {
        return if source.starts_with("local-studio:") { "BLE HID · indexed copy".into() } else { "BLE HID · known host".into() };
    }
    if let Some(s) = source.strip_prefix("local-studio:") {
        return format!("Imported · {s}");
    }
    if source == "synthetic-demo" {
        return "Synthetic demo (simulation only)".into();
    }
    if source.starts_with("local-harmony:") {
        return if source == "local-harmony:managed" || source.contains("harmony-") {
            "Harmony · indexed archive".into()
        } else {
            "Harmony · local archive".into()
        };
    }
    static SOURCES: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    let v = SOURCES.get_or_init(|| {
        serde_json::from_str(include_str!("../assets/reference/ir-sources.json"))
            .unwrap_or_default()
    });
    if let Some(map) = v.as_object() {
        for (key, s) in map {
            if source.starts_with(&format!("local-native-{key}:")) {
                return format!("Local · {}", s["label"].as_str().unwrap_or(key));
            }
            if source == format!("native-{key}")
                || s["repo"]
                    .as_str()
                    .is_some_and(|repo| source == format!("https://github.com/{repo}"))
            {
                return s["label"].as_str().unwrap_or(key).into();
            }
        }
    }
    source.into()
}

/// Search command labels using the same control aliases as the mapping editor.
pub fn command_terms(name: &str) -> String {
    let mut text = name.replace('_', " ");
    for (control, words) in [
        ("Vol+", "Volume Up Vol+"),
        ("Vol-", "Volume Down Vol-"),
        ("Ch+", "Channel Up Ch+"),
        ("Ch-", "Channel Down Ch-"),
        ("Power", "Power"),
        ("Mute", "Mute"),
        ("OK", "OK Select Enter"),
        ("Back", "Back Return"),
        ("Input", "Input Source"),
        ("Home", "Home"),
        ("Play", "Play"),
        ("Up", "Up"),
        ("Down", "Down"),
        ("Left", "Left"),
        ("Right", "Right"),
    ] {
        if crate::studio_tools::matches_control(control, name) {
            text.push(' ');
            text.push_str(words);
        }
    }
    text
}
pub fn command_matches(query: &str, record: &serde_json::Value) -> bool {
    let name = record["name"].as_str().unwrap_or("");
    let hay = format!(
        "{} {} {}",
        command_terms(name),
        record["protocol"].as_str().unwrap_or(""),
        record["kind"].as_str().unwrap_or("")
    )
    .to_lowercase();
    query
        .replace('_', " ")
        .to_lowercase()
        .split_whitespace()
        .all(|w| hay.contains(w))
}
fn local_rank(m: &Model, q: &str) -> u8 {
    let model = normalized(&m.model);
    let brand = normalized(&m.brand);
    let full = normalized(q);
    if full == model || full == format!("{brand}{model}") {
        0
    } else if full == brand {
        1
    } else if model.starts_with(&full) {
        2
    } else {
        3
    }
}
pub fn local_matches(models: &[Model], search: &Search) -> (Vec<usize>, Option<String>) {
    fn matches(models: &[Model], s: &Search) -> Vec<usize> {
        let brand = s.brand.to_lowercase();
        let mut found: Vec<_> = models
            .iter()
            .enumerate()
            .filter(|(_, m)| {
                if !s.transport.accepts(&m.source, &m.category) { return false; }
                if !brand.is_empty() && !m.brand.to_lowercase().contains(&brand) {
                    return false;
                }
                if !s.category.is_empty()
                    && !category(&m.category).eq_ignore_ascii_case(&category(&s.category))
                {
                    return false;
                }
                if !s.source.is_empty() && m.source != s.source {
                    return false;
                }
                if s.query.trim().is_empty() { return true; }
                let hay = format!(
                    "{} {} {} {} {} {}",
                    m.brand,
                    m.model,
                    m.category,
                    m.source,
                    m.path,
                    m.commands
                        .iter()
                        .filter_map(|c| c["name"].as_str())
                        .map(command_terms)
                        .collect::<Vec<_>>()
                        .join(" ")
                )
                .to_lowercase();
                let compact = normalized(&format!("{} {}", m.model, m.path));
                s.query.split_whitespace().take(12).all(|term| {
                    let n = normalized(term);
                    if term.len() == 1 && term.as_bytes()[0].is_ascii_alphanumeric() {
                        return hay
                            .split(|c: char| !c.is_alphanumeric())
                            .any(|w| w.eq_ignore_ascii_case(term));
                    }
                    hay.contains(&term.to_lowercase())
                        || (n.len() >= 4
                            && n.bytes().any(|b| b.is_ascii_digit())
                            && compact.contains(&n))
                })
            })
            .map(|(i, _)| i)
            .collect();
        found.sort_by_key(|i| {
            (
                local_rank(&models[*i], &s.query),
                models[*i].brand.to_lowercase(),
                models[*i].model.to_lowercase(),
                *i,
            )
        });
        found
    }
    let rows = matches(models, search);
    if rows.is_empty() && search.related {
        if let Some((brand, query)) = family(&search.query, &search.brand) {
            let f = Search {
                brand,
                query: query.clone(),
                related: false,
                ..search.clone()
            };
            let rows = matches(models, &f);
            if !rows.is_empty() {
                return (rows, Some(query));
            }
        }
    }
    (rows, None)
}

#[cfg(test)]
mod library_tests {
    use super::*;
    #[test]
    fn local_library_transport_classifies_native_and_indexed_hid() {
        let models = [
            Model {source:"fixture".into(),category:"TV".into(),brand:"Test".into(),model:"IR".into(),path:"ir".into(),commands:vec![],original:serde_json::Value::Null},
            Model {source:crate::ble_hid::SOURCE.into(),category:"BLE HID".into(),brand:"Test".into(),model:"HID".into(),path:"hid".into(),commands:vec![],original:serde_json::Value::Null},
            Model {source:"local-studio:picorem-ble-hid".into(),category:"Imported".into(),brand:"Test".into(),model:"HID copy".into(),path:"copy".into(),commands:vec![],original:serde_json::Value::Null},
        ];
        let all=local_matches(&models,&Search::default()).0;
        assert_eq!(all.len(),3);
        let ir=local_matches(&models,&Search {transport:Transport::Infrared,..Default::default()}).0;
        assert_eq!(ir,vec![0]);
        let ble=local_matches(&models,&Search {transport:Transport::Bluetooth,query:"Test".into(),..Default::default()}).0;
        assert_eq!(ble.len(),2);
        assert!(ble.contains(&1)&&ble.contains(&2));
    }
}
