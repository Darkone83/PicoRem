//! Local source adapters and explicit, revision-pinned online source refresh.
use crate::{catalog::Model, ir, Result};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    path::Path,
};
fn reference(name: &str, protocol: &str, original: Value) -> Value {
    json!({"name":name,"kind":"encoded","protocol":protocol,"encoding_format":"source_reference","original":original})
}
fn model(
    path: &str,
    source: &str,
    commands: Vec<Value>,
    name: Option<&str>,
    brand: Option<&str>,
    category: Option<&str>,
) -> Model {
    let parts: Vec<_> = path.split(['/', '\\']).collect();
    let file = parts.last().unwrap_or(&"Unknown");
    let stem = file.rsplit_once('.').map(|(s, _)| s).unwrap_or(file);
    Model {
        brand: brand
            .unwrap_or(
                parts
                    .get(parts.len().saturating_sub(2))
                    .unwrap_or(&"Unknown"),
            )
            .replace('_', " "),
        model: name.unwrap_or(stem).replace('_', " "),
        category: category
            .unwrap_or(
                parts
                    .get(parts.len().saturating_sub(3))
                    .unwrap_or(&"Imported"),
            )
            .replace('_', " "),
        source: source.into(),
        path: path.into(),
        commands,
        original: json!({"path":path}),
    }
}
fn pronto_lines(s: &str) -> Vec<Value> {
    let mut out = vec![];
    let mut name = "Command".to_owned();
    let mut data = String::new();
    let flush = |out: &mut Vec<Value>, name: &str, data: &str| {
        if !data.trim().is_empty() {
            out.push(
                ir::pronto(name, data).unwrap_or_else(|_| reference(name, "Pronto", json!(data))),
            );
        }
    };
    for line in s
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with('#'))
    {
        if let Some((n, b)) = line.split_once(':') {
            flush(&mut out, &name, &data);
            name = n.trim().into();
            data = b.into();
        } else {
            data.push(' ');
            data.push_str(line);
        }
    }
    flush(&mut out, &name, &data);
    out
}
fn csv_records(s: &str) -> Result<Vec<Value>> {
    let mut r = csv::Reader::from_reader(s.as_bytes());
    let headers = r.headers().map_err(|e| e.to_string())?.clone();
    let idx: Vec<_> = [
        "functionname",
        "protocol",
        "device",
        "subdevice",
        "function",
    ]
    .iter()
    .map(|k| {
        headers
            .iter()
            .position(|s| s == *k)
            .ok_or("Missing IRDB column")
    })
    .collect::<std::result::Result<_, _>>()?;
    let mut out = vec![];
    for row in r.records() {
        let row = row.map_err(|e| e.to_string())?;
        let field = |n: usize| row.get(idx[n]).unwrap_or("").trim();
        let param = |n| field(n).parse::<i64>().ok();
        if field(0).is_empty() || field(1).is_empty() {
            continue;
        }
        let (Some(d), Some(f)) = (param(2), param(4)) else {
            continue;
        };
        out.push(json!({"name":field(0),"kind":"parameters","protocol":field(1),"parameters":{"device":d,"subdevice":param(3),"function":f}}));
    }
    Ok(out)
}
fn globalcache(s: &str) -> Vec<Value> {
    let mut out = vec![];
    for (i, line) in s.lines().enumerate() {
        let Some((name, b)) = line.split_once("sendir,") else {
            continue;
        };
        let fields: Vec<_> = b.split(',').map(str::trim).collect();
        if fields.len() < 7 || !fields[0].contains(':') {
            continue;
        }
        let n = |i: usize| fields[i].parse::<u32>().ok();
        let (Some(hz), Some(count), Some(off)) = (n(2), n(3), n(4)) else {
            continue;
        };
        let Ok(cycles) = fields[5..]
            .iter()
            .map(|s| s.parse::<u32>())
            .collect::<std::result::Result<Vec<_>, _>>()
        else {
            continue;
        };
        if !(30000..=60000).contains(&hz)
            || !(1..=50).contains(&count)
            || off == 0
            || off % 2 == 0
            || off as usize > cycles.len()
            || cycles.len() % 2 != 0
            || cycles.iter().any(|n| *n == 0 || *n > 65535)
        {
            continue;
        }
        let t: Vec<_> = cycles
            .iter()
            .map(|n| ((*n as u64 * 1_000_000 + hz as u64 / 2) / hz as u64) as u32)
            .collect();
        let mut full = t.clone();
        for _ in 1..count {
            if full.len() + t.len() - off as usize + 1 > 16384 {
                break;
            }
            full.extend(&t[off as usize - 1..]);
        }
        if full.len() != t.len() + (t.len() - off as usize + 1) * (count as usize - 1) {
            continue;
        }
        let name = name.trim().trim_end_matches(':').trim();
        out.push(json!({"name":if name.is_empty(){format!("Command {}",i+1)}else{name.into()},"kind":"raw","carrier_hz":hz,"timings_us":full,"globalcache_count":count,"globalcache_offset":off}));
    }
    out
}
fn lirc(path: &str, s: &str, source: &str) -> Vec<Model> {
    let mut out = vec![];
    let mut commands = vec![];
    let mut name = "Remote".to_owned();
    let mut hz = 38000;
    let mut mode = 0;
    let mut button = String::new();
    let mut timings = vec![];
    let mut inside = false;
    let flush = |commands: &mut Vec<Value>, button: &mut String, timings: &mut Vec<u32>, hz| {
        if !button.is_empty() && !timings.is_empty() {
            commands.push(json!({"name":button.trim_start_matches("KEY_"),"kind":"raw","carrier_hz":hz,"timings_us":timings}));
        }
        button.clear();
        timings.clear();
    };
    for l in s.lines() {
        let line = l.split('#').next().unwrap_or("").trim();
        match line {
            "begin remote" => {
                inside = true;
                commands.clear();
                name = "Remote".into();
                hz = 38000;
                mode = 0;
            }
            "begin codes" if inside => mode = 1,
            "begin raw_codes" if inside => mode = 2,
            "end codes" => mode = 0,
            "end raw_codes" => {
                flush(&mut commands, &mut button, &mut timings, hz);
                mode = 0;
            }
            "end remote" => {
                if mode == 0 && !commands.is_empty() {
                    out.push(model(
                        path,
                        source,
                        std::mem::take(&mut commands),
                        Some(&name),
                        None,
                        None,
                    ));
                }
                inside = false;
            }
            _ if inside => {
                let fields: Vec<_> = line.split_whitespace().collect();
                if fields.len() < 2 {
                    continue;
                }
                if mode == 1 {
                    commands.push(reference(
                        fields[0].trim_start_matches("KEY_"),
                        "LIRC",
                        json!(fields[1..]),
                    ));
                } else if mode == 2 {
                    if fields[0] == "name" {
                        flush(&mut commands, &mut button, &mut timings, hz);
                        button = fields[1..].join(" ");
                    } else if let Ok(v) = fields
                        .iter()
                        .map(|v| v.parse::<u32>())
                        .collect::<std::result::Result<Vec<_>, _>>()
                    {
                        timings.extend(v);
                    }
                } else {
                    match fields[0] {
                        "name" => name = fields[1..].join(" "),
                        "frequency" => hz = fields[1].parse().unwrap_or(38000),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    out
}
fn xml_models(path: &str, s: &str, source: &str) -> Result<Vec<Model>> {
    let doc = roxmltree::Document::parse(s).map_err(|e| e.to_string())?;
    let root = doc.root_element();
    let mut out = vec![];
    if root.tag_name().namespace() == Some("http://www.harctoolbox.org/Girr") {
        let mut remotes: Vec<_> = doc
            .descendants()
            .filter(|n| n.has_tag_name("remote"))
            .collect();
        if remotes.is_empty() {
            remotes.push(root);
        }
        for r in remotes {
            let mut codes = vec![];
            for c in r.descendants().filter(|n| n.has_tag_name("command")) {
                let name = c.attribute("name").unwrap_or("Command");
                let raws: Vec<_> = c.children().filter(|n| n.has_tag_name("raw")).collect();
                if raws.len() == 1 {
                    let raw = raws[0];
                    let hz = raw
                        .attribute("frequency")
                        .and_then(|s| s.parse::<f64>().ok())
                        .map(|n| n.round() as u32)
                        .unwrap_or(0);
                    let mut times = vec![];
                    let mut pairs = vec![];
                    let mut valid = true;
                    for k in ["intro", "repeat", "ending"] {
                        let mut seq = vec![];
                        if let Some(n) = raw.children().find(|n| n.has_tag_name(k)) {
                            if n.children().any(|x| x.is_element()) {
                                for (i, x) in n.children().filter(|x| x.is_element()).enumerate() {
                                    if !x.has_tag_name(if i % 2 == 0 { "flash" } else { "gap" }) {
                                        valid = false;
                                        break;
                                    }
                                    if let Some(v) =
                                        x.text().and_then(|s| s.trim().parse::<u32>().ok())
                                    {
                                        seq.push(v)
                                    } else {
                                        valid = false;
                                        break;
                                    }
                                }
                            } else {
                                for (i, x) in n.text().unwrap_or("").split_whitespace().enumerate()
                                {
                                    if let Ok(v) = x.parse::<i32>() {
                                        if (i % 2 == 0 && v <= 0) || (i % 2 == 1 && v >= 0) {
                                            valid = false;
                                        }
                                        seq.push(v.unsigned_abs());
                                    } else {
                                        valid = false;
                                    }
                                }
                            }
                        }
                        if seq.len() % 2 != 0 {
                            valid = false;
                        }
                        pairs.push(seq.len() / 2);
                        times.extend(seq);
                    }
                    if valid && !times.is_empty() && hz > 0 {
                        codes.push(json!({"name":name,"kind":"raw","carrier_hz":hz,"timings_us":times,"girr_sequence_pairs":pairs}));
                        continue;
                    }
                } else if raws.is_empty() {
                    if let Some(p) = c.children().find(|n| n.has_tag_name("parameters")) {
                        let mut params = serde_json::Map::new();
                        for x in p.children().filter(|n| n.has_tag_name("parameter")) {
                            if let (Some(k), Some(v)) = (
                                x.attribute("name"),
                                x.attribute("value").and_then(|v| v.parse::<i64>().ok()),
                            ) {
                                params.insert(k.to_owned(), json!(v));
                            }
                        }
                        codes.push(json!({"name":name,"kind":"encoded","protocol":p.attribute("protocol"),"encoding_format":"girr_parameters","named_parameters":params}));
                        continue;
                    }
                }
                codes.push(reference(name, "Girr", json!(&s[c.range()])));
            }
            if !codes.is_empty() {
                out.push(model(path, source, codes, r.attribute("name"), None, None));
            }
        }
    } else {
        for d in doc.descendants().filter(|n| n.has_tag_name("device")) {
            let mut codes = vec![];
            let form = d.attribute("format").unwrap_or("");
            let hz = d
                .attribute("frequency")
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(38000);
            for b in d.children().filter(|n| n.has_tag_name("button")) {
                let name = b.attribute("label").unwrap_or("Command");
                let data = b.text().unwrap_or("");
                codes.push(if form.to_lowercase().contains("pronto") {
                    ir::pronto(name, data).unwrap_or_else(|_| reference(name, form, json!(data)))
                } else if form == "WINLIRC_RAW" {
                    let t: Vec<u32> = data
                        .split_whitespace()
                        .filter_map(|s| s.parse().ok())
                        .collect();
                    json!({"name":name,"kind":"raw","carrier_hz":hz,"timings_us":t})
                } else {
                    reference(name, form, json!(data))
                });
            }
            if !codes.is_empty() {
                out.push(model(
                    path,
                    source,
                    codes,
                    d.attribute("model"),
                    d.attribute("manufacturer"),
                    None,
                ));
            }
        }
    }
    Ok(out)
}
fn broadlink(name: &str, s: &str, encoding: &str) -> Option<Value> {
    use base64::Engine;
    let b = if encoding.eq_ignore_ascii_case("base64") {
        base64::engine::general_purpose::STANDARD.decode(s).ok()?
    } else if encoding.eq_ignore_ascii_case("hex") {
        let s = s.split_whitespace().collect::<String>();
        if s.len() % 2 != 0 || !s.is_ascii() {
            return None;
        }
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16))
            .collect::<std::result::Result<Vec<_>, _>>()
            .ok()?
    } else {
        return None;
    };
    if b.len() < 7 || b[0] != 0x26 {
        return None;
    }
    let end = 4 + u16::from_le_bytes([b[2], b[3]]) as usize;
    if end > b.len() || b[end..].iter().any(|b| *b != 0) {
        return None;
    }
    let mut off = 4;
    let mut t = vec![];
    while off < end {
        let mut n = b[off] as u32;
        off += 1;
        if n == 0 {
            if off + 2 > end {
                return None;
            }
            n = u16::from_be_bytes([b[off], b[off + 1]]) as u32;
            off += 2;
        }
        if n == 0 {
            return None;
        }
        t.push((n * 8192 + 134) / 269);
    }
    if t.is_empty() || t.len() % 2 != 0 {
        return None;
    }
    Some(
        json!({"name":name,"kind":"raw","carrier_hz":38000,"timings_us":t,"carrier_source":"broadlink_assumed_38khz","duty_permille":330,"duty_source":"assumed","broadlink_repeats":b[1]}),
    )
}
fn json_models(path: &str, s: &str, source: &str) -> Result<Vec<Model>> {
    let v: Value = serde_json::from_str(s).map_err(|e| e.to_string())?;
    if v["commands"].is_array() {
        let codes = harmony_records(&v)?;
        let brand = v["manufacturer"].as_str();
        let name = v["model"].as_str();
        return Ok(vec![model(path, source, codes, name, brand, None)]);
    }
    if let Some(commands) = v["commands"].as_object() {
        let encoding = v["commandsEncoding"].as_str().unwrap_or("Base64");
        let controller = v["supportedController"].as_str().unwrap_or("");
        let mut codes = vec![];
        fn walk(
            m: &serde_json::Map<String, Value>,
            prefix: &str,
            depth: u8,
            codes: &mut Vec<Value>,
            encoding: &str,
            controller: &str,
        ) {
            if depth > 5 {
                return;
            }
            for (k, v) in m {
                if codes.len() >= 4096 {
                    break;
                }
                let label = format!("{prefix} {k}").trim().to_owned();
                if let Some(m) = v.as_object() {
                    walk(m, &label, depth + 1, codes, encoding, controller);
                } else if let Some(s) = v.as_str() {
                    codes.push(if controller.to_lowercase().contains("broadlink") {
                        broadlink(&label, s, encoding)
                            .unwrap_or_else(|| reference(&label, "Broadlink", v.clone()))
                    } else {
                        reference(&label, controller, v.clone())
                    });
                }
            }
        }
        walk(commands, "", 0, &mut codes, encoding, controller);
        let brands = v["manufacturer"].as_str().filter(|s| !s.trim().is_empty());
        let mut out = vec![];
        let category = path.split(['/', '\\']).find_map(|p| match p {
            "media_player" => Some("Media players"),
            "fan" => Some("Fans"),
            "light" => Some("Lighting"),
            "climate" => Some("Air Conditioners"),
            _ => None,
        });
        if let Some(models) = v["supportedModels"].as_array() {
            let mut seen = std::collections::HashSet::new();
            for m in models
                .iter()
                .take(512)
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|m| !m.is_empty() && m.len() <= 200)
            {
                if seen.insert(m) && brands.is_some() && !codes.is_empty() {
                    out.push(model(
                        path,
                        source,
                        codes.clone(),
                        Some(m),
                        brands,
                        category,
                    ));
                }
            }
        }
        if out.is_empty() {
            return Err("Missing SmartIR manufacturer, models or commands".into());
        }
        return Ok(out);
    }
    let mut codes = vec![];
    if let Some(map) = v.as_object() {
        for (name, value) in map {
            if let Some(s) = value.as_str() {
                if let Ok(c) = ir::pronto(name, s) {
                    codes.push(c);
                }
            }
        }
    }
    if codes.is_empty() {
        return Err("No recognized JSON signal records".into());
    }
    Ok(vec![model(path, source, codes, None, None, None)])
}
/// Harmony code sets are local source data. A fixed RC5/RC6 toggle state
/// is not represented as a reliably transferable press.
pub fn harmony_records(data: &Value) -> Result<Vec<Value>> {
    let commands = data["commands"]
        .as_array()
        .filter(|v| v.len() <= 4096)
        .ok_or("Invalid Harmony command set")?;
    let mut out = vec![];
    for c in commands {
        let Some(name) = c["name"]
            .as_str()
            .filter(|s| !s.trim().is_empty() && s.len() <= 200)
        else {
            continue;
        };
        let proto = c["protocol"].as_str().unwrap_or("Harmony");
        let lower = proto.to_lowercase();
        let unsafe_toggle = lower.contains("toggle")
            || ["rc5", "rc6", "rc-5", "rc-6", "rc 5", "rc 6"]
                .iter()
                .any(|s| lower.contains(s));
        let mut record = if unsafe_toggle {
            None
        } else {
            c["pronto"].as_str().and_then(|s| ir::pronto(name, s).ok())
        }
        .unwrap_or_else(|| reference(name, proto, c.clone()));
        record["harmony_protocol"] = json!(proto);
        record["harmony_keycode"] = c["keycode"].clone();
        out.push(record);
    }
    if out.is_empty() {
        return Err("No named Harmony commands".into());
    }
    Ok(out)
}
// Java property escapes and continuation lines used by RemoteMaster .rmdu.
// Conflicting keys are rejected: don't guess executor identity from a partial file.
fn property_unescape(s: &str) -> Result<String> {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let code = chars.next().ok_or("Incomplete property escape")?;
        match code {
            'u' => {
                let digits: String = chars.by_ref().take(4).collect();
                if digits.len() != 4 {
                    return Err("Invalid Unicode property escape".into());
                }
                let v = u16::from_str_radix(&digits, 16)
                    .map_err(|_| "Invalid Unicode property escape")?;
                let c = char::from_u32(v as u32).ok_or("Unsupported surrogate in JP1 property")?;
                out.push(c);
            }
            't' => out.push('\t'),
            'r' => out.push('\r'),
            'n' => out.push('\n'),
            'f' => out.push('\u{000c}'),
            other => out.push(other),
        }
    }
    Ok(out)
}
fn properties(s: &str) -> Result<std::collections::HashMap<String, String>> {
    let mut out = std::collections::HashMap::new();
    let mut pending = String::new();
    for line in s.trim_start_matches('\u{feff}').lines() {
        pending.push_str(line.trim_start());
        if pending.is_empty() || pending.starts_with(['#', '!']) {
            pending.clear();
            continue;
        }
        if pending.chars().rev().take_while(|c| *c == '\\').count() % 2 == 1 {
            pending.pop();
            continue;
        }
        let split = pending
            .find(|c: char| c == '=' || c == ':' || c.is_whitespace())
            .unwrap_or(pending.len());
        let key = property_unescape(&pending[..split])?;
        let value = pending[split..].trim_start();
        let value = value.strip_prefix(['=', ':']).unwrap_or(value).trim_start();
        let value = property_unescape(value)?;
        if key != "Notes" && out.get(&key).is_some_and(|v| v != &value) {
            return Err(format!("Conflicting RMDU property: {key}"));
        }
        out.insert(key, value);
        pending.clear();
    }
    if !pending.is_empty() {
        return Err("Incomplete RMDU continued line".into());
    }
    Ok(out)
}
fn jp1(path: &str, s: &str, source: &str) -> Result<Vec<Model>> {
    let owned = properties(s)?;
    let props: std::collections::HashMap<&str, &str> = owned
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    if props.get("Protocol").is_none() {
        return Err("Not a RemoteMaster device upgrade".into());
    }
    let proto = props
        .get("Protocol.name")
        .or_else(|| props.get("ProtocolName"))
        .copied()
        .unwrap_or("Unknown");
    let bytes = |v: &str| {
        v.split_whitespace()
            .map(|s| u8::from_str_radix(s, 16))
            .collect::<std::result::Result<Vec<_>, _>>()
            .ok()
    };
    let pid = props
        .get("Protocol")
        .and_then(|s| bytes(s))
        .unwrap_or_default();
    let a = props
        .get("FixedData")
        .and_then(|s| bytes(s))
        .unwrap_or_default();
    let custom = props.keys().any(|k| {
        let k = k.to_lowercase();
        [
            "manualprotocol",
            "protocol.code",
            "protocolcode",
            "protocol.custom",
            "customcode.",
            "code.",
        ]
        .iter()
        .any(|p| k.starts_with(p))
    });
    let mut functions: Vec<_> = props
        .iter()
        .filter_map(|(k, v)| {
            k.strip_prefix("Function.")
                .and_then(|s| s.strip_suffix(".name"))
                .and_then(|s| s.parse::<u32>().ok())
                .map(|n| (n, *v))
        })
        .collect();
    functions.sort_by_key(|(n, _)| *n);
    let mut codes = vec![];
    for (n, name) in functions {
        let key = format!("Function.{n}.hex");
        let hx = props.get(key.as_str()).copied().unwrap_or("");
        let b = bytes(hx).unwrap_or_default();
        let mut value = reference(
            name,
            &format!("JP1 {proto}"),
            json!({"pid":pid,"fixed":a,"hex":hx,"original_properties":s.chars().take(8192).collect::<String>()}),
        );
        let variant = props.get("Protocol.variantName").copied().unwrap_or("");
        let parms = props
            .get("ProtocolParms")
            .map(|s| {
                s.split_whitespace()
                    .map(|x| x.parse::<i64>().ok())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if !custom {
            if let Some(mut translated) =
                crate::jp1::translate(proto, &pid, variant, &a, &b, &parms)
            {
                translated["name"] = json!(name);
                translated["jp1_executor"] = json!(proto);
                translated["jp1_hex"] = json!(hx);
                if ir::encode(&translated).is_ok() {
                    value = translated;
                }
            }
        }
        codes.push(value);
    }
    if codes.is_empty() {
        return Err("No named JP1 functions".into());
    }
    Ok(vec![model(
        path,
        source,
        codes,
        props.get("Description").copied(),
        None,
        props.get("DeviceType").copied(),
    )])
}
pub fn parse(path: &str, s: &str, source: &str) -> Result<Vec<Model>> {
    let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
    let s = s.trim_start_matches('\u{feff}');
    match ext.as_str() {
        "ir" => Ok(vec![crate::catalog::flipper(s, path, source)?]),
        "csv" => Ok(vec![model(path, source, csv_records(s)?, None, None, None)]),
        "pronto" | "hex" | "ccf" => {
            Ok(vec![model(path, source, pronto_lines(s), None, None, None)])
        }
        "txt" | "gc" | "gct" | "ircode" => {
            if s.contains("sendir,") {
                Ok(vec![model(path, source, globalcache(s), None, None, None)])
            } else if s.contains("begin remote") {
                Ok(lirc(path, s, source))
            } else {
                Ok(vec![model(path, source, pronto_lines(s), None, None, None)])
            }
        }
        "conf" | "lirc" | "lircd" => Ok(lirc(path, s, source)),
        "girr" | "xml" | "irplus" => xml_models(path, s, source),
        "json" => json_models(path, s, source),
        "rmdu" => jp1(path, s, source),
        _ => Err("Not a recognized IR source format".into()),
    }
}
pub fn parse_archive_entry(key: &str, path: &str, body: &str, source: &str) -> Result<Vec<Model>> {
    let mut models = if key == "jp1" {
        let body = body.trim_start_matches('\u{feff}');
        if body
            .lines()
            .any(|line| line.trim_start().starts_with("Protocol.name"))
        {
            let mut ms = jp1(path, body, source)?;
            let p = properties(body)?;
            let description = p.get("Description").map(String::as_str).unwrap_or("");
            let manufacturer = p.get("Manufacturer").map(String::as_str).unwrap_or("");
            let (c, b, m) = crate::source_metadata::jp1_identity(path, description, manufacturer)?;
            for model in &mut ms {
                model.category = c.clone();
                model.brand = b.clone();
                model.model = m.clone();
            }
            ms
        } else {
            km(path, body, source)?
        }
    } else {
        parse(path, body, source)?
    };
    for m in &mut models {
        crate::source_metadata::classify(key, path, m);
    }
    Ok(models)
}

fn km(path: &str, body: &str, source: &str) -> Result<Vec<Model>> {
    let mut csv = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .from_reader(body.as_bytes());
    let rows = csv
        .records()
        .take(16001)
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    if rows.len() > 16000 {
        return Err("Oversized KM text".into());
    }
    let col = |r: &csv::StringRecord, i: usize| r.get(i).unwrap_or("").trim().to_owned();
    let find = |name: &str| {
        rows.iter()
            .find(|r| col(r, 0).trim_end_matches(':').eq_ignore_ascii_case(name))
    };
    let name = find("name").ok_or("Missing KM name")?;
    let dev = find("devices").ok_or("Missing KM device parameters")?;
    let setup = find("setup").ok_or("Missing KM setup")?;
    let manual = find("manual").ok_or("Missing KM manual mode")?;
    let (table, mode) = rows
        .iter()
        .enumerate()
        .find_map(|(i, r)| {
            let mode = col(r, 1).to_ascii_uppercase();
            (col(r, 0).eq_ignore_ascii_case("ffunctions")
                && ["FOBC", "FEFC"].contains(&mode.as_str()))
            .then(|| (i, mode[1..].to_owned()))
        })
        .ok_or("No recognizable KM function table")?;
    let proto = col(dev, 1);
    let lower = proto.to_ascii_lowercase();
    let custom = rows.iter().take(100).any(|r| {
        let s = r.iter().collect::<Vec<_>>().join(" ").to_lowercase();
        s.contains("custom protocol")
            || (s.starts_with("upgrade protocol") && s.contains("manual settings"))
    });
    let num = |i| col(dev, i).parse::<u8>().ok();
    let d = num(2);
    let sub = num(3);
    let params_valid = col(dev, 3).is_empty() || sub.is_some();
    let plan = (!custom
        && params_valid
        && d.is_some()
        && col(manual, 2).starts_with("0 = 1-byte")
        && col(setup, 4).eq_ignore_ascii_case(&mode)
        && dev
            .iter()
            .skip(4)
            .all(|v| v.trim().is_empty() || v.trim() == "0"))
    .then(|| {
        let d = d.unwrap();
        let rc = |v: u8| (!v).reverse_bits();
        let rcn = |v: u8, n: u32| ((v ^ ((1u16 << n) - 1) as u8).reverse_bits()) >> (8 - n);
        let fixed_text = col(setup, 6);
        let fixed = if fixed_text.is_empty() {
            None
        } else {
            Some(
                fixed_text
                    .split_whitespace()
                    .map(|x| u8::from_str_radix(x, 16))
                    .collect::<std::result::Result<Vec<_>, _>>()
                    .ok()?,
            )
        };
        let (pid, expected, parms, reverse_only) = match lower.as_str() {
            "nec1" | "nec2" | "necx1" | "necx2" => {
                let flags = match lower.as_str() {
                    "nec1" => 0,
                    "nec2" => 1,
                    "necx1" => 48,
                    _ => 49,
                };
                if flags >= 48 && sub.is_none() {
                    return None;
                }
                let flags = if flags < 48 && sub.is_some() {
                    flags | 32
                } else {
                    flags
                };
                (
                    [0, 0x5a],
                    vec![
                        flags,
                        rc(d),
                        if flags & 32 != 0 {
                            rc(sub.unwrap_or(d ^ 255))
                        } else {
                            0
                        },
                    ],
                    vec![Some(d as i64), sub.map(i64::from)],
                    false,
                )
            }
            "panasonic" if d & 15 == 0 && sub.is_some() => {
                let sub = sub.unwrap();
                (
                    [0, 0xc9],
                    vec![rc(d) ^ rc(sub) ^ 255, rc(2), rc(32), rc(d), rc(sub)],
                    vec![Some(d as i64), Some(sub as i64)],
                    false,
                )
            }
            "samsung20" if d <= 63 && sub.is_some_and(|v| v <= 63) => (
                [0, 0x2f],
                vec![rcn(d, 6) << 2, rcn(sub.unwrap(), 6) << 2],
                vec![],
                false,
            ),
            "sharp" | "denon" if d <= 31 && sub.is_none_or(|v| v == 0) => (
                [0, 0x1c],
                vec![(rcn(d, 5) << 3) | if lower == "sharp" { 4 } else { 0 }],
                vec![],
                true,
            ),
            "jvc" | "pioneer" | "mitsubishi" if sub.is_none_or(|v| v == 0) => (
                [
                    0,
                    match lower.as_str() {
                        "jvc" => 0x34,
                        "pioneer" => 0xe2,
                        _ => 0x14,
                    },
                ],
                vec![rc(d)],
                vec![],
                false,
            ),
            _ => return None,
        };
        let data = match fixed {
            Some(bytes) if lower.starts_with("nec") || lower == "panasonic" => bytes,
            Some(bytes) if bytes == expected => bytes,
            Some(_) => return None,
            None => expected,
        };
        Some((pid, data, parms, reverse_only))
    })
    .flatten();
    let mut codes = vec![];
    for r in &rows[table + 1..] {
        let name = col(r, 0);
        let value = col(r, 1);
        if ["line notes", "notes", "end", "function notes"]
            .contains(&name.to_lowercase().trim_end_matches(':'))
        {
            break;
        }
        if name.is_empty() || name.len() > 200 || value.is_empty() {
            continue;
        }
        if codes.len() >= 4096 {
            return Err("Too many KM functions".into());
        }
        let translated = plan.as_ref().and_then(|(pid, data, parms, reverse_only)| {
            if !col(r, 2).is_empty() {
                return None;
            }
            let n = value.parse::<u8>().ok()?;
            let byte = if mode == "EFC" {
                (n.wrapping_add(156) ^ 0xae).rotate_right(3)
            } else if *reverse_only {
                n.reverse_bits()
            } else {
                (!n).reverse_bits()
            };
            let rec = crate::jp1::translate(&proto, pid, "", data, &[byte], parms)?;
            ir::encode(&rec).ok()?;
            Some(rec)
        });
        let mut rec=translated.unwrap_or_else(||reference(&name,&format!("JP1 KM {proto}"),json!({"mode":mode,"value":value,"row":r.iter().collect::<Vec<_>>(),"reason":"Unverified or unsupported executor/command"})));
        rec["name"] = json!(name);
        rec["jp1_executor"] = json!(proto);
        rec["jp1_km_mode"] = json!(mode);
        rec["jp1_km_value"] = json!(value);
        codes.push(rec);
    }
    if codes.is_empty() {
        return Err("No named KM functions".into());
    }
    let (c, b, m) = crate::source_metadata::jp1_identity(path, &col(name, 1), "")?;
    Ok(vec![model(
        path,
        source,
        codes,
        Some(&m),
        Some(&b),
        Some(&c),
    )])
}
pub fn source_list() -> Vec<(String, String)> {
    let v: Value =
        serde_json::from_str(include_str!("../assets/reference/ir-sources.json")).unwrap();
    v.as_object()
        .unwrap()
        .iter()
        .map(|(key, v)| (key.clone(), v["label"].as_str().unwrap_or(key).to_owned()))
        .collect()
}
pub fn check_cancel(cancel: &std::sync::atomic::AtomicBool) -> Result<()> {
    if cancel.load(std::sync::atomic::Ordering::Relaxed) {
        Err("Catalog operation cancelled; uncommitted changes discarded".into())
    } else {
        Ok(())
    }
}
pub fn refresh(key: &str, db: &Path) -> Result<String> {
    refresh_cancelable(key, db, &std::sync::atomic::AtomicBool::new(false))
}
pub fn refresh_cancelable(
    key: &str,
    db: &Path,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<String> {
    check_cancel(cancel)?;
    let registry: Value = serde_json::from_str(include_str!("../assets/reference/ir-sources.json"))
        .map_err(|e| e.to_string())?;
    let source = registry.get(key).ok_or("Unknown catalog source")?;
    let repo = source["repo"].as_str().ok_or("No repository")?;
    let branch = source["branch"].as_str().ok_or("No branch")?;
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(std::time::Duration::from_secs(15))
        .timeout_read(std::time::Duration::from_secs(90))
        .build();
    let mut resp = vec![];
    agent
        .get(&format!(
            "https://api.github.com/repos/{repo}/commits/{branch}"
        ))
        .set(
            "User-Agent",
            concat!("PicoRem-Studio/", env!("CARGO_PKG_VERSION")),
        )
        .call()
        .map_err(|e| e.to_string())?
        .into_reader()
        .take(1024 * 1024)
        .read_to_end(&mut resp)
        .map_err(|e| e.to_string())?;
    let info: Value = serde_json::from_slice(&resp).map_err(|e| e.to_string())?;
    let rev = info["sha"]
        .as_str()
        .filter(|s| s.len() == 40 && s.bytes().all(|c| c.is_ascii_hexdigit()))
        .ok_or("Invalid archive revision")?;
    let dir = db.parent().ok_or("Missing data directory")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    if key == "harmony" {
        let dest = dir.join(format!("harmony-{rev}.zip"));
        if dest.exists() {
            let n = crate::catalog_db::mount_harmony_managed(&dest, db, cancel, rev)?;
            return Ok(format!(
                "Harmony: indexed {n} devices from cached revision {rev}"
            ));
        }
    }
    let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    let max = if key == "harmony" {
        2 * 1024 * 1024 * 1024
    } else {
        512 * 1024 * 1024
    };
    let mut reader = agent
        .get(&format!("https://codeload.github.com/{repo}/zip/{rev}"))
        .set(
            "User-Agent",
            concat!("PicoRem-Studio/", env!("CARGO_PKG_VERSION")),
        )
        .call()
        .map_err(|e| e.to_string())?
        .into_reader()
        .take(max + 1);
    let mut n = 0;
    let mut block = vec![0u8; 128 * 1024];
    loop {
        check_cancel(cancel)?;
        let count = reader.read(&mut block).map_err(|e| e.to_string())?;
        if count == 0 {
            break;
        }
        n += count as u64;
        tmp.write_all(&block[..count]).map_err(|e| e.to_string())?;
    }
    if n > max {
        return Err("Source archive exceeds size limit".into());
    }
    tmp.flush().map_err(|e| e.to_string())?;
    if key == "harmony" {
        let dest = dir.join(format!("harmony-{rev}.zip"));
        tmp.persist(&dest).map_err(|e| e.to_string())?;
        let n = crate::catalog_db::mount_harmony_managed(&dest, db, cancel, rev)?;
        return Ok(format!("Harmony: indexed {n} devices, revision {rev}"));
    }
    let source_id = format!("native-{key}");
    index_archive(
        tmp.path(),
        key,
        db,
        &source_id,
        rev,
        source["license"].as_str().unwrap_or("Review source rights"),
        true,
        cancel,
    )
}
/// Index an explicitly selected local ZIP using the same source rules as a
/// downloaded snapshot. It gets a distinct content-addressed source ID.
pub fn import_local_archive(
    path: &Path,
    key: &str,
    db: &Path,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<String> {
    check_cancel(cancel)?;
    if key == "harmony" {
        return crate::catalog_db::mount_harmony_cancelable(path, db, cancel)
            .map(|n| format!("Indexed {n} Harmony devices"));
    }
    let max = 512 * 1024 * 1024;
    let mut f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    if f.metadata().map_err(|e| e.to_string())?.len() > max {
        return Err("Local ZIP exceeds size limit".into());
    }
    let mut hash = Sha256::new();
    let mut buf = [0; 128 * 1024];
    loop {
        check_cancel(cancel)?;
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    let rev = format!("{:x}", hash.finalize());
    let source = format!("local-native-{key}:{rev}");
    // Local archives can either be GitHub ZIPs or already root-relative.
    let z = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
    let strip_root = !z
        .file_names()
        .any(|n| crate::source_metadata::accepted_entry(key, n, false).is_some())
        || z.file_names().any(|n| {
            n.split('/').next().is_some_and(|root| {
                root.ends_with("-main")
                    || root.ends_with("-master")
                    || root.rsplit_once('-').is_some_and(|(_, s)| {
                        s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit())
                    })
            })
        });
    drop(z);
    index_archive(
        path,
        key,
        db,
        &source,
        &rev,
        "User-provided source archive; review source rights",
        strip_root,
        cancel,
    )
}
pub fn index_archive(
    path: &Path,
    key: &str,
    db: &Path,
    source_id: &str,
    rev: &str,
    license: &str,
    strip_root: bool,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<String> {
    check_cancel(cancel)?;
    if let Some(parent) = db.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut z = zip::ZipArchive::new(std::fs::File::open(path).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    if z.len() > 600000 {
        return Err("Too many archive entries".into());
    }
    let mut conn = rusqlite::Connection::open(db).map_err(|e| e.to_string())?;
    conn.execute_batch("CREATE TABLE IF NOT EXISTS models(id TEXT PRIMARY KEY,source TEXT,revision TEXT,path TEXT,category TEXT,brand TEXT,model TEXT,commands TEXT,command_names TEXT,license TEXT); CREATE TABLE IF NOT EXISTS harmony_refs(id TEXT PRIMARY KEY,codeset TEXT); CREATE TABLE IF NOT EXISTS harmony_mounts(source TEXT PRIMARY KEY,root TEXT); CREATE TABLE IF NOT EXISTS duplicate_index(id TEXT PRIMARY KEY,identity TEXT NOT NULL); CREATE TABLE IF NOT EXISTS import_issues(source TEXT,revision TEXT,path TEXT,reason TEXT,original TEXT); CREATE TABLE IF NOT EXISTS snapshots(source TEXT PRIMARY KEY,revision TEXT,imported TEXT,models INTEGER,commands INTEGER,rejected INTEGER,archive_sha256 TEXT); CREATE INDEX IF NOT EXISTS native_models_source ON models(source); CREATE INDEX IF NOT EXISTS native_models_brand ON models(brand COLLATE NOCASE); CREATE INDEX IF NOT EXISTS native_models_category ON models(category); CREATE INDEX IF NOT EXISTS duplicate_identity ON duplicate_index(identity,id);").map_err(|e|e.to_string())?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let mut count = 0;
    let mut rejected = 0;
    let mut expanded = 0;
    let mut seen = std::collections::HashSet::new();
    let mut command_count = 0usize;
    let mut partial_issues = 0usize;
    tx.execute(
        "DELETE FROM duplicate_index WHERE id IN (SELECT id FROM models WHERE source=?1)",
        [&source_id],
    )
    .map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM import_issues WHERE source=?1", [&source_id])
        .map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM models WHERE source=?1", [&source_id])
        .map_err(|e| e.to_string())?;
    {
        let mut stmt = tx
            .prepare("INSERT OR REPLACE INTO models VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)")
            .map_err(|e| e.to_string())?;
        let mut dup = tx
            .prepare("INSERT OR REPLACE INTO duplicate_index VALUES(?1,?2)")
            .map_err(|e| e.to_string())?;
        for i in 0..z.len() {
            check_cancel(cancel)?;
            let mut f = z.by_index(i).map_err(|e| e.to_string())?;
            if f.is_dir() {
                continue;
            }
            let Some(path) = crate::source_metadata::accepted_entry(key, f.name(), strip_root)
                .map(str::to_owned)
            else {
                continue;
            };
            if f.size() > 16 * 1024 * 1024 || !seen.insert(path.clone()) {
                rejected += 1;
                continue;
            }
            expanded += f.size();
            if expanded > 2 * 1024 * 1024 * 1024 {
                return Err("Catalog expanded-byte limit; prior snapshot retained".into());
            }
            let mut data = Vec::new();
            if (&mut f)
                .take(16 * 1024 * 1024 + 1)
                .read_to_end(&mut data)
                .is_err()
                || data.len() > 16 * 1024 * 1024
            {
                rejected += 1;
                continue;
            }
            let s = match String::from_utf8(data) {
                Ok(s) => s,
                Err(e) if key == "jp1" => e.into_bytes().into_iter().map(char::from).collect(),
                Err(_) => {
                    rejected += 1;
                    if rejected <= 1000 {
                        tx.execute(
                            "INSERT INTO import_issues VALUES (?1,?2,?3,?4,'')",
                            rusqlite::params![
                                source_id,
                                rev,
                                path,
                                "Unreadable UTF-8 source entry"
                            ],
                        )
                        .map_err(|e| e.to_string())?;
                    }
                    continue;
                }
            };
            let models = match parse_archive_entry(key, &path, &s, source_id) {
                Ok(models) if models.iter().any(|m| !m.commands.is_empty()) => models,
                other => {
                    rejected += 1;
                    if rejected <= 1000 {
                        let reason = other
                            .err()
                            .unwrap_or_else(|| "No recognized command records".into());
                        tx.execute(
                            "INSERT INTO import_issues VALUES (?1,?2,?3,?4,?5)",
                            rusqlite::params![
                                source_id,
                                rev,
                                path,
                                reason,
                                s.chars().take(4096).collect::<String>()
                            ],
                        )
                        .map_err(|e| e.to_string())?;
                    }
                    continue;
                }
            };
            for m in models.into_iter().filter(|m| {
                m.source != "synthetic-demo" && !m.commands.is_empty() && m.commands.len() <= 4096
            }) {
                let commands = serde_json::to_string(&m.commands).map_err(|e| e.to_string())?;
                let id = format!(
                    "{:x}",
                    Sha256::digest(format!("{source_id}:{}:{}:{}", m.path, m.brand, m.model))
                );
                let unsupported = m
                    .commands
                    .iter()
                    .filter(|c| crate::catalog::encode(c).is_err())
                    .count();
                if unsupported > 0 && partial_issues < 1000 {
                    partial_issues += 1;
                    tx.execute("INSERT INTO import_issues VALUES (?1,?2,?3,?4,?5)",rusqlite::params![source_id,rev,m.path,format!("{unsupported} command(s) retained as non-transferable source records"),s.chars().take(4096).collect::<String>()]).map_err(|e|e.to_string())?;
                }
                let fingerprint = crate::studio_tools::duplicate_identity(&m);
                let names = m
                    .commands
                    .iter()
                    .filter_map(|v| v["name"].as_str())
                    .map(crate::discovery::command_terms)
                    .collect::<Vec<_>>()
                    .join(" ");
                stmt.execute(rusqlite::params![
                    id, source_id, rev, m.path, m.category, m.brand, m.model, commands, names,
                    license
                ])
                .map_err(|e| e.to_string())?;
                dup.execute(rusqlite::params![id, fingerprint])
                    .map_err(|e| e.to_string())?;
                count += 1;
                command_count += m.commands.len();
            }
        }
    }
    check_cancel(cancel)?;
    if count == 0 {
        return Err("No valid models found; previous catalog retained".into());
    }
    tx.execute("INSERT OR REPLACE INTO snapshots VALUES (?1,?2,strftime('%Y-%m-%dT%H:%M:%fZ','now'),?3,?4,?5,'')",rusqlite::params![source_id,rev,count,command_count,rejected]).map_err(|e|e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(format!(
        "Indexed {count} models; {rejected} files not usable; revision {rev}"
    ))
}
