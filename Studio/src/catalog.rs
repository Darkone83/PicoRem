use crate::{err, put16, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{io::Read, path::Path};
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Model {
    pub brand: String,
    pub model: String,
    pub category: String,
    pub source: String,
    pub path: String,
    pub commands: Vec<Value>,
    pub original: Value,
}
#[derive(Default, Serialize, Deserialize)]
pub struct Catalog {
    pub models: Vec<Model>,
}
impl Catalog {
    pub fn import(&mut self, path: &Path) -> Result<usize> {
        let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
        if meta.len() > 256 * 1024 * 1024 {
            return err("Archive exceeds 256 MiB limit");
        }
        let mut added = vec![];
        let ext = path
            .extension()
            .and_then(|x| x.to_str())
            .unwrap_or("")
            .to_lowercase();
        match ext.as_str() {
            "json" => {
                if meta.len() > 64 * 1024 * 1024 {
                    return err("JSON import exceeds 64 MiB");
                }
                let b = std::fs::read(path).map_err(|e| e.to_string())?;
                let value: Value = serde_json::from_slice(&b).map_err(|e| e.to_string())?;
                let root = match value.get("format").and_then(Value::as_str) {
                    Some("PicoRem.Studio.Backup") => {
                        if value["kind"] != "ir" || value["schema"] != 1 {
                            return err("Only Studio IR backups are supported here");
                        }
                        let canonical =
                            serde_json::to_vec(&value["payload"]).map_err(|e| e.to_string())?;
                        let hash = format!("{:x}", Sha256::digest(&canonical));
                        if value["sha256"].as_str() != Some(&hash) {
                            return err("Backup checksum mismatch; original is untouched");
                        }
                        &value["payload"]
                    }
                    Some("PicoRem.Studio.IRStaging") => &value,
                    _ => &value,
                };
                if let Some(array) = root.get("models").and_then(Value::as_array) {
                    for m in array {
                        added.push(serde_json::from_value(m.clone()).map_err(|e| e.to_string())?);
                    }
                } else if let Some(models) = root
                    .get("installed")
                    .or_else(|| root.get("models"))
                    .and_then(Value::as_object)
                {
                    for (id, v) in models {
                        let commands = v["commands"].as_array().ok_or("Missing model commands")?;
                        if commands.is_empty() || commands.len() > 4096 {
                            return err("Invalid model command count");
                        }
                        let field = |k: &str| v[k].as_str().unwrap_or("Unknown").to_owned();
                        added.push(Model {
                            brand: field("brand"),
                            model: field("model"),
                            category: field("category"),
                            source: field("source"),
                            path: format!("{} · {}", id, field("path")),
                            commands: commands.clone(),
                            original: v.clone(),
                        });
                    }
                } else {
                    added.extend(crate::sources::parse(
                        &path.to_string_lossy(),
                        &String::from_utf8_lossy(&b),
                        "local JSON",
                    )?);
                }
                if let Some(m) = root.get("learned").and_then(Value::as_object) {
                    if !m.is_empty() {
                        added.push(Model {
                            brand: "PicoRem".into(),
                            model: "Learned commands".into(),
                            category: "Learned".into(),
                            source: "legacy learned".into(),
                            path: path.display().to_string(),
                            commands: m.values().cloned().collect(),
                            original: root["learned"].clone(),
                        });
                    }
                }
            }
            "ir" => {
                if meta.len() > 2 * 1024 * 1024 {
                    return err("IR file exceeds limit");
                }
                let s = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
                added.push(flipper(&s, &path.to_string_lossy(), "local Flipper")?)
            }
            "zip" => {
                let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
                let mut z = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
                let mut total = 0;
                let source = if path.file_name().is_some_and(|n| n == "demo-ir.zip") {
                    "synthetic-demo"
                } else {
                    "local Flipper ZIP"
                };
                for i in 0..z.len() {
                    let mut f = z.by_index(i).map_err(|e| e.to_string())?;
                    let name = f.name().to_owned();
                    if ![
                        "ir", "csv", "conf", "lirc", "girr", "xml", "irplus", "json", "rmdu",
                        "pronto", "hex", "txt", "gc",
                    ]
                    .contains(
                        &name
                            .rsplit('.')
                            .next()
                            .unwrap_or("")
                            .to_lowercase()
                            .as_str(),
                    ) || f.size() > 2 * 1024 * 1024
                    {
                        continue;
                    }
                    total += f.size();
                    if total > 128 * 1024 * 1024 || added.len() >= 30000 {
                        return err("Archive exceeds import resource budget");
                    }
                    let mut s = String::new();
                    if (&mut f)
                        .take(2 * 1024 * 1024 + 1)
                        .read_to_string(&mut s)
                        .is_ok()
                    {
                        if let Ok(m) = crate::sources::parse(&name, &s, source) {
                            added.extend(m)
                        }
                    }
                }
            }
            _ => {
                if meta.len() > 16 * 1024 * 1024 {
                    return err("IR source exceeds size limit");
                }
                let s = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
                added.extend(crate::sources::parse(
                    &path.to_string_lossy(),
                    &s,
                    "local source",
                )?);
            }
        }
        self.add_models(added)
    }
    pub fn add_models(&mut self, mut added: Vec<Model>) -> Result<usize> {
        added.retain(|m| !m.commands.is_empty() && m.commands.len() <= 4096);
        if added.is_empty() {
            return err("No supported IR model records found");
        }
        let mut seen: std::collections::HashSet<_> = self
            .models
            .iter()
            .map(|m| {
                (
                    m.source.clone(),
                    m.path.clone(),
                    m.brand.clone(),
                    m.model.clone(),
                    m.category.clone(),
                    serde_json::to_string(&m.commands).unwrap_or_default(),
                )
            })
            .collect();
        let mut n = 0;
        for m in added {
            if seen.insert((
                m.source.clone(),
                m.path.clone(),
                m.brand.clone(),
                m.model.clone(),
                m.category.clone(),
                serde_json::to_string(&m.commands).unwrap_or_default(),
            )) {
                self.models.push(m);
                n += 1;
            }
        }
        Ok(n)
    }
}
pub(crate) fn flipper(s: &str, path: &str, source: &str) -> Result<Model> {
    let mut commands = Vec::new();
    let mut block = std::collections::BTreeMap::<String, String>::new();
    let flush = |b: &mut std::collections::BTreeMap<String, String>, c: &mut Vec<Value>| {
        if let Some(name) = b.get("name") {
            let v = match b.get("type").map(String::as_str) {
                Some("parsed") => {
                    json!({"name":name,"kind":"parsed","protocol":b.get("protocol"),"address_hex":b.get("address").map(|s|s.replace(' ',"")),"command_hex":b.get("command").map(|s|s.replace(' ',""))})
                }
                Some("raw") => {
                    json!({"name":name,"kind":"raw","carrier_hz":b.get("frequency").and_then(|s|s.parse::<u32>().ok()),"timings_us":b.get("data").map(|s|s.split_whitespace().map(str::parse::<u32>).collect::<std::result::Result<Vec<_>,_>>().ok()).flatten(),"duty_permille":b.get("duty_cycle").and_then(|s|s.parse::<f32>().ok()).map(|d|(d*1000.0).round() as u32)})
                }
                _ => json!({"name":name,"kind":"encoded","original":b}),
            };
            c.push(v);
        }
        b.clear();
    };
    for line in s.lines() {
        if let Some((k, v)) = line.split_once(':') {
            let k = k.trim();
            if k == "name" {
                flush(&mut block, &mut commands)
            }
            block.insert(k.into(), v.trim().into());
        }
    }
    flush(&mut block, &mut commands);
    if commands.is_empty() || commands.len() > 4096 {
        return err("No valid Flipper records");
    }
    let bits: Vec<_> = path.split(['/', '\\']).collect();
    let last = bits.last().unwrap_or(&"Unknown");
    let source = if path.to_lowercase().contains("synthetic/")
        || path.to_lowercase().contains("synthetic\\")
    {
        "synthetic-demo"
    } else {
        source
    };
    Ok(Model {
        model: last.trim_end_matches(".ir").replace('_', " "),
        brand: bits
            .get(bits.len().saturating_sub(2))
            .unwrap_or(&"Unknown")
            .replace('_', " "),
        category: bits
            .get(bits.len().saturating_sub(3))
            .unwrap_or(&"Other")
            .replace('_', " "),
        source: source.into(),
        path: path.into(),
        commands,
        original: json!({"raw_text":s}),
    })
}
fn hex(s: &str) -> Result<Vec<u8>> {
    let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    if !s.is_ascii() || s.len() % 2 != 0 {
        return err("Invalid hex");
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).map_err(|_| "Invalid hex".into()))
        .collect()
}
pub fn encode(v: &Value) -> Result<(u16, Vec<u8>)> {
    let kind = v["kind"].as_str().unwrap_or("");
    if kind == "mqtt" { return crate::mqtt::encode(v).map(|b| (crate::mqtt::ROUTE, b)); }
    if kind == "hid" { return crate::ble_hid::encode(v).map(|b| (crate::ble_hid::ROUTE, b)); }
    if kind != "udp" && kind != "ble" {
        return crate::ir::encode(v).map(|b| (0, b));
    }
    match kind {
        "udp" => {
            let ip: std::net::Ipv4Addr = v["host"]
                .as_str()
                .ok_or("Invalid host")?
                .parse()
                .map_err(|_| "Invalid host")?;
            let a = ip.octets();
            let port = v["port"]
                .as_u64()
                .and_then(|x| u16::try_from(x).ok())
                .filter(|x| *x > 0)
                .ok_or("Invalid port")?;
            let payload = hex(v["data_hex"].as_str().ok_or("Missing data")?)?;
            if a[0] == 0 || a[0] == 127 || a[0] >= 224 || payload.is_empty() || payload.len() > 122
            {
                return err("Invalid UDP route");
            }
            let mut b = a.to_vec();
            put16(&mut b, port);
            b.extend(payload);
            Ok((1, b))
        }
        "ble" => {
            let peer = v["peer"].as_str().ok_or("Missing peer")?;
            let mut a = hex(&peer.replace(':', ""))?;
            let ty = v["address_type"]
                .as_u64()
                .filter(|x| *x <= 3)
                .ok_or("Invalid BLE address type")?;
            let handle = v["handle"]
                .as_u64()
                .and_then(|x| u16::try_from(x).ok())
                .filter(|x| *x > 0)
                .ok_or("Invalid handle")?;
            let payload = hex(v["data_hex"].as_str().ok_or("Missing payload")?)?;
            if a.len() != 6 || a.iter().all(|x| *x == 0) || payload.is_empty() || payload.len() > 20
            {
                return err("Invalid BLE route");
            }
            a.reverse();
            let mut b = vec![ty as u8];
            b.extend(a);
            put16(&mut b, handle);
            b.extend(payload);
            Ok((2, b))
        }
        _ => err("Catalog-only: native renderer not yet implemented"),
    }
}
impl Catalog {
    /// Read existing Studio cache without modifying it, importing at most 500
    /// materialized models matching all search tokens. Lazy Harmony references
    /// remain in the legacy cache until their code sets have been materialized.
    pub fn import_cache(&mut self, path: &Path, query: &str) -> Result<(usize, usize)> {
        let db = rusqlite::Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|e| e.to_string())?;
        let tokens: Vec<String> = query
            .split_whitespace()
            .take(12)
            .map(|x| {
                format!(
                    "%{}%",
                    x.to_lowercase()
                        .replace('\\', "\\\\")
                        .replace('%', "\\%")
                        .replace('_', "\\_")
                )
            })
            .collect();
        let where_sql = if tokens.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}",vec!["lower(brand || ' ' || model || ' ' || category || ' ' || source) LIKE ? ESCAPE '\\'";tokens.len()].join(" AND "))
        };
        let n: usize = db
            .query_row(
                &format!("SELECT COUNT(*) FROM models{where_sql}"),
                rusqlite::params_from_iter(tokens.iter()),
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        let mut stmt=db.prepare(&format!("SELECT id,source,revision,path,category,brand,model,commands,license FROM models{where_sql} ORDER BY brand,model LIMIT 500")).map_err(|e|e.to_string())?;
        let mut rows = stmt
            .query(rusqlite::params_from_iter(tokens.iter()))
            .map_err(|e| e.to_string())?;
        let mut imported = 0;
        let mut seen: std::collections::HashSet<(String, String)> = self
            .models
            .iter()
            .map(|m| (m.source.clone(), m.path.clone()))
            .collect();
        while let Some(row) = rows.next().map_err(|e| e.to_string())? {
            let col = |i| row.get::<_, String>(i).map_err(|e| e.to_string());
            let (id, source, revision, path, category, brand, model, commands, license) = (
                col(0)?,
                col(1)?,
                col(2)?,
                col(3)?,
                col(4)?,
                col(5)?,
                col(6)?,
                col(7)?,
                col(8)?,
            );
            if commands.len() > 4 * 1024 * 1024 {
                continue;
            }
            let commands: Vec<Value> =
                serde_json::from_str(&commands).map_err(|e| e.to_string())?;
            let key = format!("{id} · {path}");
            if commands.is_empty() || !seen.insert((source.clone(), key.clone())) {
                continue;
            }
            let original = json!({"id":id,"source":source,"revision":revision,"path":path,"category":category,"brand":brand,"model":model,"license":license});
            self.models.push(Model {
                brand,
                model,
                category,
                source,
                path: key,
                commands,
                original,
            });
            imported += 1;
        }
        Ok((imported, n))
    }
}
