//! PC-side interchange with Python RC2 r0.25. Staging is never a device payload.
use crate::{
    catalog::{self, Model},
    workspace::Workspace,
    Result,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    path::Path,
};

pub const STAGING_CAPACITY: usize = 7_340_032 - 4096;
pub const SETTINGS_LIMIT: usize = 12 * 1024 * 1024;
pub const IR_LIMIT: usize = 12 * 1024 * 1024;
const BACKUP: &str = "PicoRem.Studio.Backup";
const BUNDLE: &str = "PicoRem.Studio.Workspace";
const STAGING: &str = "PicoRem.Studio.IRStaging";

fn canonical(v: &Value) -> Result<Vec<u8>> {
    serde_json::to_vec(v).map_err(|e| e.to_string())
}
fn digest(v: &Value) -> Result<String> {
    Ok(format!("{:x}", Sha256::digest(canonical(v)?)))
}
fn envelope(kind: &str, payload: &Value) -> Result<Value> {
    // Python RC2 does not require or parse created; keep it explicitly null rather than
    // inventing a timestamp. The payload checksum is the actual interchange contract.
    Ok(
        json!({"format":BACKUP,"schema":1,"kind":kind,"created":null,
        "payload":payload,"sha256":digest(payload)?}),
    )
}
fn checked_payload<'a>(v: &'a Value, format: &str, kind: Option<&str>) -> Result<&'a Value> {
    if v["format"] != format
        || v["schema"] != 1
        || kind.is_some_and(|k| v["kind"] != k)
        || !v["payload"].is_object()
    {
        return Err(format!("Invalid {format} schema/domain"));
    }
    if v["sha256"].as_str() != Some(&digest(&v["payload"])?) {
        return Err(format!("{format} checksum mismatch; nothing imported"));
    }
    Ok(&v["payload"])
}
pub fn decode_python_bundle(raw: &[u8]) -> Result<(Workspace, Vec<String>)> {
    if raw.len() > 2 * (SETTINGS_LIMIT + IR_LIMIT) {
        return Err("Workspace backup exceeds limit".into());
    }
    let v: Value = serde_json::from_slice(raw).map_err(|e| e.to_string())?;
    let p = checked_payload(&v, BUNDLE, None)?;
    if p.as_object().unwrap().len() != 2 {
        return Err("Invalid combined workspace domains".into());
    }
    let settings = checked_payload(&p["settings"], BACKUP, Some("settings"))?;
    let ir = checked_payload(&p["ir"], BACKUP, Some("ir"))?;
    if canonical(settings)?.len() > SETTINGS_LIMIT || canonical(ir)?.len() > IR_LIMIT {
        return Err("Python workspace domain exceeds limit".into());
    }
    // Validate all IR models and learned records before migration; no partial disk mutation.
    validate_ir(ir)?;
    Workspace::import_legacy(settings.clone(), ir.clone())
}
pub fn encode_python_bundle(workspace: &Workspace) -> Result<Vec<u8>> {
    let s = workspace
        .legacy_settings
        .as_ref()
        .ok_or("No imported Python settings to export")?;
    let i = workspace
        .legacy_ir
        .as_ref()
        .ok_or("No imported Python IR records to export")?;
    validate_ir(i)?;
    let p = json!({"settings":envelope("settings",s)?,"ir":envelope("ir",i)?});
    canonical(&json!({"format":BUNDLE,"schema":1,"payload":p,"sha256":digest(&p)?}))
}
fn string(v: &Value, n: usize) -> bool {
    v.as_str()
        .is_some_and(|s| !s.is_empty() && s.chars().count() <= n)
}
fn number(v: &Value, lo: i64, hi: i64) -> bool {
    v.as_i64().is_some_and(|x| (lo..=hi).contains(&x))
}
fn hex8(v: &Value) -> bool {
    v.as_str()
        .is_some_and(|s| s.len() == 8 && s.bytes().all(|c| c.is_ascii_hexdigit()))
}
pub fn validate_command(c: &Value) -> Result<()> {
    let good = string(&c["id"], 128)
        && string(&c["name"], 200)
        && match c["kind"].as_str() {
            Some("hid") => crate::ble_hid::encode(c).is_ok(),
            Some("mqtt") => crate::mqtt::encode(c).is_ok(),
            Some("udp" | "ble") => {
                let payload = c["data_hex"].as_str().is_some_and(|s| {
                    s.is_ascii()
                        && s.split_ascii_whitespace().all(|part| {
                            part.len() % 2 == 0 && part.bytes().all(|b| b.is_ascii_hexdigit())
                        })
                });
                let peer = c["kind"] != "ble"
                    || c["peer"].as_str().is_some_and(|s| {
                        s.split(':').count() == 6
                            && s.split(':').all(|part| {
                                part.len() == 2 && part.bytes().all(|b| b.is_ascii_hexdigit())
                            })
                    });
                payload && peer && catalog::encode(c).is_ok()
            }
            Some("parsed") => {
                string(&c["protocol"], 64) && hex8(&c["address_hex"]) && hex8(&c["command_hex"])
            }
            Some("parameters") => {
                string(&c["protocol"], 64)
                    && c["encoding_status"] == "catalog_only"
                    && c["parameters"].as_object().is_some_and(|p| {
                        p.len() == 3
                            && p.contains_key("subdevice")
                            && number(&c["parameters"]["device"], -1, 0xffffffff)
                            && number(&c["parameters"]["function"], -1, 0xffffffff)
                            && (c["parameters"]["subdevice"].is_null()
                                || number(&c["parameters"]["subdevice"], -1, 0xffffffff))
                    })
            }
            Some("encoded") => {
                string(&c["protocol"], 64)
                    && c["encoding_status"] == "catalog_only"
                    && match c["encoding_format"].as_str() {
                        Some("source_reference") => c["original"]
                            .as_str()
                            .is_some_and(|s| s.chars().count() <= 8192),
                        Some("girr_parameters") => {
                            c["named_parameters"].as_object().is_some_and(|p| {
                                !p.is_empty()
                                    && p.len() <= 64
                                    && p.iter().all(|(k, v)| {
                                        !k.is_empty() && k.chars().count() <= 64 && v.is_i64()
                                    })
                            })
                        }
                        _ => {
                            c["protocol"] == "LIRC"
                                && c["code_words"].as_array().is_some_and(|a| {
                                    !a.is_empty()
                                        && a.len() <= 64
                                        && a.iter().all(|v| {
                                            v.as_str().is_some_and(|s| {
                                                if let Some(h) = s
                                                    .strip_prefix("0x")
                                                    .or_else(|| s.strip_prefix("0X"))
                                                {
                                                    !h.is_empty()
                                                        && h.len() <= 16
                                                        && h.bytes().all(|b| b.is_ascii_hexdigit())
                                                } else {
                                                    !s.is_empty()
                                                        && s.len() <= 20
                                                        && s.bytes().all(|b| b.is_ascii_digit())
                                                }
                                            })
                                        })
                                })
                                && c["lirc_metadata"].as_object().is_some_and(|p| {
                                    p.len() <= 128
                                        && p.iter().all(|(k, v)| {
                                            !k.is_empty()
                                                && k.chars().count() <= 128
                                                && string(v, 4096)
                                        })
                                })
                        }
                    }
            }
            Some("raw") => {
                let t = c["timings_us"].as_array();
                let basic = number(&c["carrier_hz"], 1000, 1_000_000)
                    && number(&c["duty_permille"], 1, 1000)
                    && t.is_some_and(|a| {
                        !a.is_empty()
                            && a.len() <= 16384
                            && a.iter().all(|v| number(v, 1, 10_000_000))
                            && a.iter().map(|v| v.as_u64().unwrap()).sum::<u64>() <= 60_000_000
                    });
                let girr = c.get("girr_sequence_pairs").is_none()
                    || c["girr_sequence_pairs"].as_array().is_some_and(|a| {
                        a.len() == 3
                            && a.iter().all(|v| number(v, 0, 8192))
                            && a[0].as_u64().unwrap() + a[1].as_u64().unwrap() > 0
                            && t.is_some_and(|t| {
                                2 * a.iter().map(|v| v.as_u64().unwrap()).sum::<u64>()
                                    == t.len() as u64
                            })
                    });
                let pronto = c.get("pronto_hex").is_none()
                    || c["pronto_hex"].as_str().is_some_and(|s| {
                        s.split_whitespace().all(|w| w.len() == 4)
                            && crate::ir::pronto(c["name"].as_str().unwrap_or("Command"), s)
                                .is_ok_and(|r| {
                                    ["carrier_hz", "timings_us", "intro_pairs", "repeat_pairs"]
                                        .iter()
                                        .all(|k| r[*k] == c[*k])
                                        && c["duty_permille"] == 330
                                        && c["duty_source"] == "assumed"
                                        && c["repeat_model"] == "unknown"
                                        && s == s
                                            .split_whitespace()
                                            .map(str::to_uppercase)
                                            .collect::<Vec<_>>()
                                            .join(" ")
                                })
                    });
                basic && girr && pronto
            }
            _ => false,
        };
    if good {
        Ok(())
    } else {
        Err(format!(
            "Invalid Python-compatible command: {}",
            c["name"].as_str().unwrap_or("unnamed")
        ))
    }
}
fn validate_model(id: &str, m: &Value) -> Result<()> {
    if m["id"] != id
        || ![
            "id", "source", "revision", "path", "category", "brand", "model", "license",
        ]
        .iter()
        .all(|k| string(&m[*k], 1024))
    {
        return Err(format!("Invalid model metadata: {id}"));
    }
    let a = m["commands"]
        .as_array()
        .filter(|a| !a.is_empty() && a.len() <= 4096)
        .ok_or("Invalid model command count")?;
    let mut seen = HashSet::new();
    for c in a {
        if c["kind"] == "hid" || c["kind"] == "mqtt" { return Err("BLE HID and MQTT commands belong in the native catalog, not Python IR staging".into()); }
        validate_command(c)?;
        if !seen.insert(c["id"].as_str().unwrap()) {
            return Err("Duplicate command identity".into());
        }
    }
    Ok(())
}
fn validate_ir(i: &Value) -> Result<()> {
    let m = i["installed"]
        .as_object()
        .ok_or("Missing installed IR models")?;
    let l = i["learned"]
        .as_object()
        .ok_or("Missing learned IR commands")?;
    if i.as_object().is_none_or(|v| v.len() != 2) {
        return Err("Invalid IR domain".into());
    }
    for (id, v) in m {
        validate_model(id, v)?;
    }
    for (id, v) in l {
        if v["kind"] == "hid" || v["kind"] == "mqtt" { return Err("BLE HID and MQTT cannot be stored as learned IR".into()); }
        validate_command(v)?;
        if v["id"] != id.as_str() {
            return Err("Learned command identity mismatch".into());
        }
    }
    if canonical(&i["installed"])?.len() > STAGING_CAPACITY
        || canonical(&i["learned"])?.len() > 2_097_152 - 4096
    {
        return Err("Python IR domain exceeds provisional capacity".into());
    }
    Ok(())
}
/// Convert legacy model records without synthesizing a signal or guessing a protocol.
pub fn legacy_models(ir: &Value) -> Result<Vec<Model>> {
    validate_ir(ir)?;
    let mut a = Vec::new();
    for (id, v) in ir["installed"].as_object().unwrap() {
        a.push(to_model(id, v));
    }
    if !ir["learned"].as_object().unwrap().is_empty() {
        a.push(Model {
            brand: "PicoRem".into(),
            model: "Learned commands".into(),
            category: "Learned".into(),
            source: "legacy learned".into(),
            path: "Python workspace / learned".into(),
            commands: ir["learned"]
                .as_object()
                .unwrap()
                .values()
                .cloned()
                .collect(),
            original: ir["learned"].clone(),
        });
    }
    Ok(a)
}
fn to_model(id: &str, v: &Value) -> Model {
    let field = |k: &str| v[k].as_str().unwrap_or("Unknown").to_owned();
    Model {
        brand: field("brand"),
        model: field("model"),
        category: field("category"),
        source: field("source"),
        path: format!("{id} · {}", field("path")),
        commands: v["commands"].as_array().unwrap().clone(),
        original: v.clone(),
    }
}
/// Stage the original model metadata and explicitly selected commands, retaining
/// catalog-only records as references. Stable subset identities prevent overwrites.
pub fn subset(m: &Model, selected: &[usize]) -> Result<Value> {
    if selected.is_empty() || selected.len() > 4096 {
        return Err("Select 1–4096 commands to stage".into());
    }
    let mut indices = selected.to_vec();
    indices.sort_unstable();
    indices.dedup();
    let mut commands = Vec::new();
    let mut ids = HashSet::new();
    for j in indices {
        let original = m.commands.get(j).ok_or("Invalid command selection")?;
        let mut c = original.clone();
        if !c.is_object() {
            return Err("Invalid command record".into());
        }
        if !string(&c["id"], 128) {
            c["id"] = json!(format!("cmd-{}", &digest(&json!([j, original]))?[..32]));
        }
        if !ids.insert(c["id"].as_str().unwrap().to_owned()) {
            return Err("Duplicate command identity; cannot stage".into());
        }
        match c["kind"].as_str() {
            Some("hid" | "mqtt") => return Err("HID/MQTT is not supported by Python IR staging; use the native catalog and workspace backup".into()),
            Some("udp" | "ble") => {
                if let Ok((kind, payload)) = catalog::encode(&c) {
                    let record = recover_command(
                        c["name"].as_str().unwrap_or("Command"),
                        c["id"].as_str().unwrap(),
                        kind,
                        &payload,
                    )?;
                    for (k, v) in record.as_object().unwrap() {
                        c[k] = v.clone();
                    }
                }
            }
            Some("parsed") => {
                for k in ["address_hex", "command_hex"] {
                    if let Some(s) = c[k].as_str() {
                        c[k] = json!(s.split_whitespace().collect::<String>());
                    }
                }
            }
            Some("parameters") => {
                c["encoding_status"] = json!("catalog_only");
                if c["parameters"].is_object() && c["parameters"].get("subdevice").is_none() {
                    c["parameters"]["subdevice"] = Value::Null;
                }
            }
            Some("encoded") => c["encoding_status"] = json!("catalog_only"),
            Some("raw") => {
                if c.get("duty_permille").is_none() {
                    c["duty_permille"] = json!(330);
                    c["duty_source"] = json!("assumed");
                }
                if let Some(s) = c["pronto_hex"].as_str() {
                    c["pronto_hex"] = json!(s
                        .split_whitespace()
                        .map(str::to_uppercase)
                        .collect::<Vec<_>>()
                        .join(" "));
                    c["duty_source"] = json!("assumed");
                    c["repeat_model"] = json!("unknown");
                }
            }
            _ => {}
        }
        validate_command(&c)?;
        // No normalization may change a previously executable native wire command.
        if let Ok(before) = catalog::encode(original) {
            if catalog::encode(&c).ok() != Some(before) {
                return Err("Staging normalization would change the signal".into());
            }
        }
        commands.push(c);
    }
    let meta = |k: &str, fallback: &str| {
        m.original[k]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or(fallback)
            .to_owned()
    };
    let mut v = if m.original.is_object() {
        m.original.clone()
    } else {
        json!({})
    };
    for (k, s) in [
        ("source", m.source.clone()),
        ("revision", meta("revision", "local")),
        ("path", meta("path", &m.path)),
        ("category", m.category.clone()),
        ("brand", m.brand.clone()),
        ("model", m.model.clone()),
        (
            "license",
            meta("license", "Unknown / original source terms apply"),
        ),
    ] {
        v[k] = json!(if s.is_empty() {
            "Unknown".to_owned()
        } else {
            s
        });
    }
    let full_model = commands.len() == m.commands.len();
    v["commands"] = json!(commands);
    // Preserve a complete original model identity; subsets/new sources get a content identity.
    let id = if full_model && string(&m.original["id"], 1024) {
        m.original["id"].as_str().unwrap().to_owned()
    } else {
        v.as_object_mut().unwrap().remove("id");
        format!("stage-{}", &digest(&v)?[..32])
    };
    v["id"] = json!(id);
    validate_model(&id, &v)?;
    Ok(v)
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Queue {
    pub models: BTreeMap<String, Value>,
}
impl Queue {
    pub fn value(&self) -> Value {
        json!({"format":STAGING,"schema":1,"models":self.models})
    }
    pub fn encode(&self) -> Result<Vec<u8>> {
        for (id, v) in &self.models {
            validate_model(id, v)?;
        }
        let bytes = canonical(&self.value())?;
        if bytes.len() > STAGING_CAPACITY {
            return Err("IR staging exceeds Python provisional capacity".into());
        }
        Ok(bytes)
    }
    pub fn decode(raw: &[u8]) -> Result<Self> {
        if raw.len() > STAGING_CAPACITY {
            return Err("IR staging exceeds size limit".into());
        }
        let v: Value = serde_json::from_slice(raw).map_err(|e| e.to_string())?;
        if v["format"] != STAGING || v["schema"] != 1 || !v["models"].is_object() {
            return Err("Not a Python RC2 IR staging file".into());
        }
        let q = Self {
            models: serde_json::from_value(v["models"].clone()).map_err(|e| e.to_string())?,
        };
        q.encode()?;
        Ok(q)
    }
    pub fn merge(&self, other: &Self) -> Result<Self> {
        let mut next = self.clone();
        for (id, v) in &other.models {
            if let Some(old) = next.models.get(id) {
                if old != v {
                    return Err(format!(
                        "Staging identity collision: {id}; existing data retained"
                    ));
                }
            } else {
                next.models.insert(id.clone(), v.clone());
            }
        }
        next.encode()?;
        Ok(next)
    }
    pub fn add(&self, v: Value) -> Result<Self> {
        let id = v["id"].as_str().ok_or("Missing model identity")?.to_owned();
        self.merge(&Self {
            models: BTreeMap::from([(id, v)]),
        })
    }
    pub fn command_count(&self) -> usize {
        self.models
            .values()
            .map(|v| v["commands"].as_array().map_or(0, Vec::len))
            .sum()
    }
    pub fn catalog_models(&self) -> Vec<Model> {
        self.models.iter().map(|(id, v)| to_model(id, v)).collect()
    }
    pub fn save(&self, path: &Path) -> Result<()> {
        let bytes = self.encode()?;
        let dir = path.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
        use std::io::Write;
        tmp.write_all(&bytes)
            .and_then(|_| tmp.as_file().sync_all())
            .map_err(|e| e.to_string())?;
        tmp.persist(path).map_err(|e| e.to_string())?;
        Ok(())
    }
    pub fn ir_backup(&self) -> Result<Vec<u8>> {
        self.encode()?;
        let data = json!({"installed":self.models,"learned":{}});
        validate_ir(&data)?;
        canonical(&envelope("ir", &data)?)
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|v| format!("{v:02x}")).collect()
}
/// Reverse only validated, byte-reproducible IR/UDP/BLE records. Mirrors the
/// Python profile recovery representation rather than guessing source protocols.
pub fn recover_command(name: &str, id: &str, kind: u16, b: &[u8]) -> Result<Value> {
    use crate::{u16le, u32le};
    let mut c = json!({"id":id,"name":name});
    match kind {
        0 => {
            crate::ir::wire_capabilities(b)?;
            let n = u16le(b, 4) as usize;
            let fmt = u16le(b, 6);
            let stride = if fmt == 1 { 4 } else { 2 };
            let start = if fmt == 4 { 18 } else { 8 };
            let end = start + stride * n;
            let wave = |s: &[u8], stride: usize| -> Vec<u32> {
                s.chunks_exact(stride)
                    .map(|v| {
                        if stride == 4 {
                            u32le(v, 0)
                        } else {
                            u16le(v, 0) as u32
                        }
                    })
                    .collect()
            };
            c["kind"] = json!("raw");
            c["carrier_hz"] = json!(u32le(b, 0));
            c["duty_permille"] = json!(333);
            c["timings_us"] = json!(wave(&b[start..end], stride));
            match fmt {
                1 => c["sequence"] = json!(true),
                2 | 3 => {
                    c["toggle_protocol"] = json!(if fmt == 2 { "rc5" } else { "rc6" });
                    c["alternate_timings_us"] = json!(wave(&b[end + 2..], 2));
                }
                4 => {
                    c["initial_period_us"] = json!(u32le(b, 8));
                    c["repeat_period_us"] = json!(u32le(b, 12));
                    c["repeat_timings_us"] = json!(wave(&b[end..], 2));
                    c["repeat_exact"] = json!(true);
                }
                _ => {}
            }
        }
        1 if (7..=128).contains(&b.len()) => {
            c["kind"] = json!("udp");
            c["host"] = json!(format!("{}.{}.{}.{}", b[0], b[1], b[2], b[3]));
            c["port"] = json!(u16le(b, 4));
            c["data_hex"] = json!(hex(&b[6..]));
        }
        2 if (10..=29).contains(&b.len()) => {
            c["kind"] = json!("ble");
            c["peer"] = json!(b[1..7]
                .iter()
                .rev()
                .map(|v| format!("{v:02X}"))
                .collect::<Vec<_>>()
                .join(":"));
            c["address_type"] = json!(b[0]);
            c["handle"] = json!(u16le(b, 7));
            c["data_hex"] = json!(hex(&b[9..]));
        }
        crate::mqtt::ROUTE => c = crate::mqtt::record(name, id, b)?,
        crate::ble_hid::ROUTE => c = crate::ble_hid::record(name, id, b)?,
        _ => return Err("Unsupported wire command kind".into()),
    }
    validate_command(&c)?;
    if catalog::encode(&c).ok() != Some((kind, b.to_vec())) {
        return Err(format!(
            "{name}: original signal cannot be reproduced exactly"
        ));
    }
    Ok(c)
}

/// Explicit compatibility export, NOT a native layout backup. Python RC2
/// cannot represent PDP4 geometry, styling, page links or gestures. Flatten
/// command/gesture buttons into ordered legacy touch tiles; preserve every
/// command as an extra, every physical/nav assignment and activity sequence.
pub fn project_python_workspace(w: &Workspace, q: &Queue) -> Result<Vec<u8>> {
    use crate::{layout, studio_tools, u16le};
    if w.contexts.iter().any(|c| layout::base_info(&c.project.base).is_ok_and(|i| i.routes.iter().any(|r| matches!(*r, crate::ble_hid::ROUTE | crate::mqtt::ROUTE)))) {
        return Err("Python RC2 cannot represent BLE HID or MQTT commands. Use a native workspace backup to preserve all routes.".into());
    }
    let mut ir = w
        .legacy_ir
        .clone()
        .unwrap_or_else(|| json!({"installed":{},"learned":{}}));
    for (id, e) in &w.learned {
        if ir["learned"].get(id).is_some_and(|old| old != &e.record) {
            return Err(format!("Learned IR identity conflict: {id}"));
        }
        ir["learned"][id] = e.record.clone();
    }
    validate_ir(&ir)?;
    let installed = ir["installed"].as_object_mut().unwrap();
    for (id, m) in &q.models {
        if installed.get(id).is_some_and(|old| old != m) {
            return Err(format!("Staging and original IR identity conflict: {id}"));
        }
        installed.insert(id.clone(), m.clone());
    }
    let mut settings = json!({"profiles":{},"activities":{},"active":null,
        "preferences":{"brightness":60,"accent":"#60dfe7","dim_seconds":w.simulation_power.dim,"sleep_seconds":w.simulation_power.sleep,"dormant_seconds":w.simulation_power.dormant},"background":null});
    if let Some(original) = &w.legacy_settings {
        if let Some(p) = original["preferences"].as_object() {
            for k in [
                "brightness",
                "accent",
                "theme",
                "startup_animation",
                "wallpaper_fit",
                "wallpaper_anchor",
                "cpu_fixed",
            ] {
                if let Some(v) = p.get(k) {
                    settings["preferences"][k] = v.clone();
                }
            }
        }
    }
    for field in ["dim_seconds", "sleep_seconds", "dormant_seconds"] {
        if !number(&settings["preferences"][field], 0, 86400) {
            return Err("Preview power timeout exceeds Python limit".into());
        }
    }
    for ctx in &w.contexts {
        let result = (|| -> Result<()> {
            let p = &ctx.project;
            p.compile()?;
            let b = &p.base;
            let i = layout::base_info(b)?;
            let sid = format!("recovered-{}", hex(&b[i.ext + 4..i.ext + 20]));
            let domain = if i.kind == 1 {
                "activities"
            } else {
                "profiles"
            };
            if settings["profiles"].get(&sid).is_some()
                || settings["activities"].get(&sid).is_some()
            {
                return Err("Duplicate remote identity; resolve before exporting".into());
            }
            let mid = format!("native-{}", &hex(&Sha256::digest(b))[..32]);
            let mut commands = Vec::new();
            for (n, &off) in i.offsets.iter().enumerate() {
                if i.routes[n] != 3 {
                    commands.push(recover_command(
                        &i.names[n],
                        &format!("cmd-{n:03}"),
                        i.routes[n],
                        &b[off + 28..off + 28 + u16le(b, off + 24) as usize],
                    )?);
                }
            }
            let m = json!({"id":mid,"source":"picorem-device","revision":"Native PDP4 projection","path":format!("PicoRem/{sid}"),
                "category":"Recovered","brand":"Unknown","model":p.name,"license":"User device profile; original source metadata unavailable","commands":commands});
            validate_model(&mid, &m)?;
            let installed = ir["installed"].as_object_mut().unwrap();
            if installed.get(&mid).is_some_and(|old| old != &m) {
                return Err("Native compatibility model identity collision".into());
            }
            installed.insert(mid.clone(), m);
            let route = |n: usize| json!([mid, format!("cmd-{n:03}")]);
            let mut routes = serde_json::Map::new();
            let mut macros = serde_json::Map::new();
            let mut assign = |label: &str, n: usize| -> Result<()> {
                if n >= i.routes.len() {
                    return Err("Invalid projected route".into());
                }
                if i.routes[n] == 3 {
                    let steps = studio_tools::macro_steps(p, n)?;
                    macros.insert(
                        label.to_owned(),
                        json!(steps
                            .into_iter()
                            .map(
                                |(idx, delay)| json!({"route":route(idx as usize),"delay_ms":delay})
                            )
                            .collect::<Vec<_>>()),
                    );
                } else {
                    routes.insert(label.to_owned(), route(n));
                }
                Ok(())
            };
            for n in 0..i.names.len() {
                assign(&format!("extra:cmd-{n:03}"), n)?;
            }
            for (n, k) in layout::KEYS.iter().enumerate() {
                if b[40 + n] != 255 {
                    assign(k, b[40 + n] as usize)?;
                }
            }
            for (n, k) in ["Up", "Left", "OK", "Right", "Down"].iter().enumerate() {
                if b[i.ext + 24 + n] != 255 {
                    assign(k, b[i.ext + 24 + n] as usize)?;
                }
            }
            let mut tiles = Vec::new();
            let mut hold = serde_json::Map::new();
            let policy = |h: &crate::simulation::HoldPolicy| json!({"mode":if h.repeat{"repeat"}else{"once"},"delay_ms":h.delay_ms.clamp(100,5000),"interval_ms":h.interval_ms.clamp(100,5000)});
            for k in layout::KEYS
                .iter()
                .chain(["Up", "Left", "OK", "Right", "Down"].iter())
            {
                if let Some(h) = ctx
                    .hold
                    .get(*k)
                    .or_else(|| ctx.hold.get(&format!("touch:{k}")))
                {
                    hold.insert(k.to_string(), policy(h));
                }
            }
            let mut add_tile = |n: usize, label: String, repeat: bool| -> Result<()> {
                if tiles.len() >= 64 {
                    return Err("More than 64 legacy touch controls: keep native backup or simplify a copy before export".into());
                }
                let control = format!("extra:tile:{:02}", tiles.len());
                assign(&control, n)?;
                if let Some(h) = ctx.hold.get(&format!("touch:{label}")) {
                    hold.insert(control.clone(), policy(h));
                } else if repeat {
                    hold.insert(
                        control.clone(),
                        json!({"mode":"repeat","delay_ms":400,"interval_ms":150}),
                    );
                }
                tiles.push(json!({"control":control,"label":label}));
                Ok(())
            };
            // Page order and spatial reading order determine the projected tile order.
            for page in &p.pages {
                let mut widgets: Vec<_> = page.widgets.iter().collect();
                widgets.sort_by_key(|w| (w.y, w.x));
                for w in widgets {
                    match w.kind {
                        1 => {
                            let n = w.action as usize;
                            let label = if w.label.trim().is_empty() {
                                i.names.get(n).ok_or("Invalid widget action")?.clone()
                            } else {
                                w.label.clone()
                            };
                            add_tile(n, label, w.repeat)?;
                        }
                        10 => {
                            for (dir, &n) in ["Up", "Down", "Left", "Right", "Tap", "Long press"]
                                .iter()
                                .zip(w.gesture.iter())
                            {
                                if n != 255 {
                                    add_tile(
                                        n as usize,
                                        format!("Touchpad {dir}"),
                                        w.repeat && !matches!(*dir, "Tap" | "Long press"),
                                    )?;
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            // Python's control macro count is bounded even when a macro is exposed
            // on multiple keys/tiles; fail rather than producing an unreadable backup.
            if macros.len() > 128 {
                return Err("Legacy macro assignment limit exceeded".into());
            }
            let mut c = json!({"name":p.name,"routes":routes,"layout":tiles,"hold":hold});
            if c["layout"].as_array().unwrap().is_empty() {
                c["recovered_custom_empty"] = json!(true);
            }
            if !macros.is_empty() {
                c["control_macros"] = json!(macros);
            }
            if i.kind == 1 {
                let (start, stop) = layout::activity_steps(b)?;
                let steps =
                    |seq: Vec<layout::ActivityStep>| {
                        seq.into_iter().map(|s|{
                    let mut v=json!({"route":route(s.command as usize),"delay_ms":s.delay_ms});
                    if s.retain!=[0;8]{v["retain"]=json!(format!("#{}",hex(&s.retain)));}
                    v
                }).collect::<Vec<_>>()
                    };
                c["sequence"] = json!(steps(start));
                c["stop_sequence"] = json!(steps(stop));
            }
            settings[domain][&sid] = c;
            if w.selected.as_ref() == Some(&ctx.id) {
                settings["active"] = json!(sid);
            }
            Ok(())
        })();
        result.map_err(|e| format!("{}: {e}", ctx.project.name))?;
    }
    if settings["profiles"].as_object().unwrap().len() > 256
        || settings["activities"].as_object().unwrap().len() > 256
    {
        return Err("Python context count exceeds limit".into());
    }
    if canonical(&settings)?.len() > 1_048_576 - 4096 {
        return Err("Python settings exceed provisional CONFIG allowance".into());
    }
    // Validate that the projection can be opened by the native legacy importer
    // before allowing it to be used as a backup. Actual Python tests separately.
    validate_ir(&ir)?;
    let (_, errors) = Workspace::import_legacy(settings.clone(), ir.clone())?;
    if !errors.is_empty() {
        return Err(format!(
            "Projection not safely migratable: {}",
            errors.join("; ")
        ));
    }
    let p = json!({"settings":envelope("settings",&settings)?,"ir":envelope("ir",&ir)?});
    canonical(&json!({"format":BUNDLE,"schema":1,"payload":p,"sha256":digest(&p)?}))
}
