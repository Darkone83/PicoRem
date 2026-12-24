//! User-managed learned/imported IR records. No automatic hardware learning.
use crate::{
    catalog::{self, Model},
    interop, Result,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Learned {
    pub record: Value,
    pub source: String,
    pub path: String,
    pub license: String,
}
pub type Store = BTreeMap<String, Learned>;
fn hash(v: &Value) -> Result<String> {
    Ok(format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(v).map_err(|e| e.to_string())?)
    ))
}
pub fn validate(store: &Store) -> Result<()> {
    if store.len() > 4096 {
        return Err("Learned library exceeds 4096 records".into());
    }
    for (id, e) in store {
        if e.record["id"].as_str() != Some(id)
            || e.source.is_empty()
            || e.path.len() > 4096
            || e.license.len() > 4096
            || ["udp", "ble", "hid", "mqtt"].contains(&e.record["kind"].as_str().unwrap_or(""))
        {
            return Err("Invalid learned IR identity or metadata".into());
        }
        interop::validate_command(&e.record)?;
    }
    Ok(())
}
/// Import using the existing Python-compatible normalizer. Exact executable
/// duplicates are idempotent even under another name; non-executable source
/// references are deduplicated by the record itself. Existing names win.
pub fn add_model(store: &mut Store, m: &Model, indices: &[usize]) -> Result<usize> {
    if m.source == "synthetic-demo" {
        return Err("Demo signals cannot be learned records".into());
    }
    let model = interop::subset(m, indices)?;
    let mut next = store.clone();
    let mut added = 0;
    for c in model["commands"]
        .as_array()
        .ok_or("No selected IR commands")?
    {
        if ["udp", "ble", "hid", "mqtt"].contains(&c["kind"].as_str().unwrap_or("")) {
            return Err("Learned IR library accepts IR records only".into());
        }
        let mut record = c.clone();
        let identity = if let Ok((kind, b)) = catalog::encode(&record) {
            json!([kind, b])
        } else {
            let mut v = record.clone();
            v.as_object_mut().unwrap().remove("id");
            v
        };
        let id = format!("learned-{}", &hash(&identity)?[..32]);
        record["id"] = json!(id);
        let e = Learned {
            record,
            source: m.source.clone(),
            path: m.path.clone(),
            license: model["license"]
                .as_str()
                .unwrap_or("Original source terms apply")
                .into(),
        };
        if let Some(old) = next.get(&id) {
            if let (Ok(a), Ok(b)) = (catalog::encode(&old.record), catalog::encode(&e.record)) {
                if a != b {
                    return Err("Learned command identity collision".into());
                }
            }
            continue;
        }
        next.insert(id, e);
        added += 1;
    }
    validate(&next)?;
    *store = next;
    Ok(added)
}
pub fn rename(store: &mut Store, id: &str, name: &str) -> Result<()> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 200 {
        return Err("Enter a learned command name (1–200 characters)".into());
    }
    let mut next = store.clone();
    next.get_mut(id).ok_or("Learned command missing")?.record["name"] = json!(name);
    validate(&next)?;
    *store = next;
    Ok(())
}
pub fn record_models(store: &Store) -> Vec<Model> {
    store.iter().map(|(id,e)|Model{brand:"PicoRem".into(),model:e.record["name"].as_str().unwrap_or("Learned IR").into(),category:"Learned".into(),
        source:"user learned IR".into(),path:format!("Learned/{id}"),commands:vec![e.record.clone()],
        original:json!({"id":id,"source":e.source,"path":e.path,"license":e.license,"revision":"local"})}).collect()
}
/// Copy the imported Python learned domain into the new native library without
/// modifying the preserved Python originals; retain invalid/unsupported originals
/// in legacy_ir and report any incompatible record.
pub fn migrate(store: &mut Store, ir: &Value) -> Vec<String> {
    let mut issues = vec![];
    if let Some(map) = ir["learned"].as_object() {
        for (id, c) in map {
            let m = Model {
                brand: "PicoRem".into(),
                model: "Learned".into(),
                category: "Learned".into(),
                source: "Python learned IR".into(),
                path: format!("Python/learned/{id}"),
                commands: vec![c.clone()],
                original: json!({"license":"User-provided IR; original source terms apply"}),
            };
            if let Err(e) = add_model(store, &m, &[0]) {
                issues.push(format!("Learned {id}: {e}; original retained"));
            }
        }
    }
    issues
}
