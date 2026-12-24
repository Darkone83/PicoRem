//! Native persistent workspace. Individual profiles remain independently editable.
use crate::{
    catalog::encode,
    layout::{self, ActivityStep, Project, KEYS},
    put16, u16le, Result,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
};
#[derive(Clone, Serialize, Deserialize)]
pub struct Context {
    pub id: String,
    pub project: Project,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub roles: [String; 3],
    #[serde(default)]
    pub hold: BTreeMap<String, crate::simulation::HoldPolicy>,
}
impl Context {
    pub fn new(project: Project, description: String) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            project,
            description,
            roles: Default::default(),
            hold: Default::default(),
        }
    }
    pub fn activity(&self) -> bool {
        layout::base_info(&self.project.base).is_ok_and(|i| i.kind == 1)
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Workspace {
    pub contexts: Vec<Context>,
    pub selected: Option<String>,
    pub dark: bool,
    pub legacy_settings: Option<Value>,
    pub legacy_ir: Option<Value>,
    pub simulation_power: crate::simulation::PowerPolicy,
    pub preview_wallpaper: Option<String>,
    pub learned: crate::learned::Store,
}
impl Default for Workspace {
    fn default() -> Self {
        Self {
            contexts: vec![],
            selected: None,
            dark: true,
            legacy_settings: None,
            legacy_ir: None,
            simulation_power: Default::default(),
            preview_wallpaper: None,
            learned: Default::default(),
        }
    }
}
impl Workspace {
    pub fn load(path: &Path) -> Result<Self> {
        let raw = std::fs::read(path).map_err(|e| e.to_string())?;
        Self::decode(&raw)
    }
    pub fn decode(raw: &[u8]) -> Result<Self> {
        let value: Value = serde_json::from_slice(raw).map_err(|e| e.to_string())?;
        if !value["contexts"].is_array() {
            return Err(
                "Not a native workspace; use the Python workspace importer for legacy backups"
                    .into(),
            );
        }
        let w: Self = serde_json::from_value(value).map_err(|e| e.to_string())?;
        let mut ids = std::collections::HashSet::new();
        for c in &w.contexts {
            if !ids.insert(&c.id) {
                return Err("Duplicate workspace identity".into());
            }
            c.project.validate_layout()?;
            if !c.project.base.is_empty() {
                layout::base_info(&c.project.base)?;
            }
        }
        crate::learned::validate(&w.learned)?;
        Ok(w)
    }
    pub fn save(&self, path: &Path) -> Result<()> {
        let data = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))
            .map_err(|e| e.to_string())?;
        use std::io::Write;
        tmp.write_all(&data)
            .and_then(|_| tmp.as_file().sync_all())
            .map_err(|e| e.to_string())?;
        tmp.persist(path).map_err(|e| e.to_string())?;
        Ok(())
    }
    pub fn import_legacy(settings: Value, ir: Value) -> Result<(Self, Vec<String>)> {
        let unwrap = |v: Value, kind: &str| -> Result<Value> {
            if v["format"] == "PicoRem.Studio.Backup" {
                if v["kind"] != kind || v["schema"] != 1 {
                    return Err("Incorrect legacy backup domain".into());
                }
                let b = serde_json::to_vec(&v["payload"]).map_err(|e| e.to_string())?;
                if v["sha256"].as_str() != Some(&format!("{:x}", Sha256::digest(b))) {
                    return Err("Legacy backup checksum mismatch".into());
                }
                Ok(v["payload"].clone())
            } else {
                Ok(v)
            }
        };
        let settings = unwrap(settings, "settings")?;
        let ir = unwrap(ir, "ir")?;
        if !settings["profiles"].is_object()
            || !settings["activities"].is_object()
            || !ir["installed"].is_object()
            || !ir["learned"].is_object()
        {
            return Err(
                "Select Python settings.json and ir.json (or the corresponding backups)".into(),
            );
        }
        let mut w = Workspace {
            legacy_settings: Some(settings.clone()),
            legacy_ir: Some(ir.clone()),
            simulation_power: crate::simulation::PowerPolicy::from_legacy(&settings["preferences"]),
            ..Default::default()
        };
        let mut failures = crate::learned::migrate(&mut w.learned, &ir);
        if !settings["background"].is_null() {
            use base64::Engine;
            let result = (|| -> Result<String> {
                let bg = &settings["background"];
                let raw = base64::engine::general_purpose::STANDARD
                    .decode(
                        bg["original_b64"]
                            .as_str()
                            .ok_or("Missing background data")?,
                    )
                    .map_err(|e| e.to_string())?;
                if bg["sha256"].as_str() != Some(&format!("{:x}", Sha256::digest(&raw))) {
                    return Err("Python background checksum mismatch".into());
                }
                let prefs = &settings["preferences"];
                let anchor = match prefs["wallpaper_anchor"].as_str() {
                    Some("top") => 1,
                    Some("bottom") => 2,
                    Some("left") => 3,
                    Some("right") => 4,
                    _ => 0,
                };
                let pixels = crate::appearance::prepare_bytes(
                    &raw,
                    prefs["wallpaper_fit"] == "fit",
                    anchor,
                )?;
                Ok(base64::engine::general_purpose::STANDARD.encode(pixels))
            })();
            match result {
                Ok(bg) => w.preview_wallpaper = Some(bg),
                Err(e) => failures.push(format!("Preview background: {e}; original retained")),
            }
        }
        for domain in ["profiles", "activities"] {
            for (id, c) in settings[domain].as_object().unwrap() {
                match legacy_context(id, c, &ir, domain == "activities") {
                    Ok((p, hold)) => w.contexts.push(Context {
                        id: id.clone(),
                        project: p,
                        description: "Imported from Python Studio".into(),
                        roles: Default::default(),
                        hold,
                    }),
                    Err(e) => failures.push(format!("{}: {e}", c["name"].as_str().unwrap_or(id))),
                }
            }
        }
        w.selected = settings["active"]
            .as_str()
            .filter(|id| w.contexts.iter().any(|c| c.id == *id))
            .map(str::to_owned);
        Ok((w, failures))
    }
}
pub fn clean_name(s: &str, n: usize) -> String {
    let s: String = s
        .chars()
        .filter(|c| c.is_ascii() && !c.is_control())
        .take(n)
        .collect();
    if s.trim().is_empty() {
        "Unnamed".into()
    } else {
        s
    }
}
pub fn append_command(p: &mut Project, name: &str, route: u16, payload: &[u8]) -> Result<u8> {
    if p.base.is_empty() {
        p.base = layout::make_base(
            &clean_name(&p.name, 31),
            &[(name.into(), route, payload.to_vec())],
        )?;
        return Ok(0);
    }
    let i = layout::base_info(&p.base)?;
    for (n, &pos) in i.offsets.iter().enumerate() {
        let len = u16le(&p.base, pos + 24) as usize;
        if i.routes[n] == route && &p.base[pos + 28..pos + 28 + len] == payload {
            return Ok(n as u8);
        }
    }
    if i.names.len() >= 128 || payload.is_empty() || payload.len() > 4096 || route > 5
        || (route == crate::mqtt::ROUTE && !crate::mqtt::valid(payload))
        || (route == crate::ble_hid::ROUTE && !crate::ble_hid::valid(payload)) {
        return Err("Command capacity or record invalid".into());
    }
    let mut b = p.base.clone();
    let mut record = vec![];
    let original = clean_name(name, 23);
    let mut label = original.clone();
    let mut suffix = 2;
    while i.names.contains(&label) {
        let tail = format!(" ({suffix})");
        label = format!(
            "{}{}",
            &original[..original.len().min(23 - tail.len())],
            tail
        );
        suffix += 1;
    }
    layout::fixed(&mut record, &label, 24);
    put16(&mut record, payload.len() as u16);
    put16(&mut record, route);
    record.extend(payload);
    b.splice(i.ext..i.ext, record);
    b[6..8].copy_from_slice(&((i.names.len() + 1) as u16).to_le_bytes());
    layout::base_info(&b)?;
    p.base = b;
    Ok(i.names.len() as u8)
}
pub fn merge_commands(p: &mut Project, source: &Project) -> Result<Vec<u8>> {
    let i = layout::base_info(&source.base)?;
    let mut out = p.clone();
    let mut indices = vec![];
    for (n, &pos) in i.offsets.iter().enumerate() {
        let len = u16le(&source.base, pos + 24) as usize;
        let mut data = source.base[pos + 28..pos + 28 + len].to_vec();
        if i.routes[n] == 3 {
            for x in data.chunks_exact_mut(3) {
                x[0] = *indices.get(x[0] as usize).ok_or("Invalid source macro")?;
            }
        }
        indices.push(append_command(&mut out, &i.names[n], i.routes[n], &data)?);
    }
    *p = out;
    Ok(indices)
}
pub fn auto_map(p: &mut Project, only_missing: bool) -> Result<usize> {
    let i = layout::base_info(&p.base)?;
    let mut changed = 0;
    for (label, pos) in KEYS.iter().enumerate().map(|(n, k)| (*k, 40 + n)).chain(
        ["Up", "Left", "OK", "Right", "Down"]
            .iter()
            .enumerate()
            .map(|(n, k)| (*k, i.ext + 24 + n)),
    ) {
        if only_missing && p.base[pos] != 255 {
            continue;
        }
        let mut unique = BTreeMap::new();
        for (n, name) in i.names.iter().enumerate() {
            if i.routes[n] == 3 || !crate::studio_tools::matches_control(label, name) {
                continue;
            }
            let o = i.offsets[n];
            let len = u16le(&p.base, o + 24) as usize;
            unique
                .entry((i.routes[n], p.base[o + 28..o + 28 + len].to_vec()))
                .or_insert(n as u8);
        }
        if unique.len() == 1 {
            let next = *unique.values().next().unwrap();
            if p.base[pos] != next {
                p.base[pos] = next;
                changed += 1;
            }
        }
    }
    Ok(changed)
}
fn legacy_context(
    id: &str,
    c: &Value,
    ir: &Value,
    activity: bool,
) -> Result<(Project, BTreeMap<String, crate::simulation::HoldPolicy>)> {
    let mut p = Project {
        name: clean_name(c["name"].as_str().unwrap_or(id), 31),
        ..Default::default()
    };
    let mut aliases = BTreeMap::<String, u8>::new();
    let mut indexes = HashMap::<(String, String), u8>::new();
    fn resolve(
        p: &mut Project,
        route: &Value,
        ir: &Value,
        indexes: &mut HashMap<(String, String), u8>,
    ) -> Result<u8> {
        let a = route
            .as_array()
            .filter(|a| a.len() == 2)
            .ok_or("Invalid legacy route")?;
        let mid = a[0].as_str().ok_or("Missing model ID")?;
        let cid = a[1].as_str().ok_or("Missing command ID")?;
        let key = (mid.into(), cid.into());
        if let Some(n) = indexes.get(&key) {
            return Ok(*n);
        }
        let cmd = if mid == "learned" {
            ir["learned"].get(cid)
        } else {
            let m = &ir["installed"][mid];
            if m["source"] == "synthetic-demo" {
                return Err("Synthetic model".into());
            }
            m["commands"]
                .as_array()
                .and_then(|a| a.iter().find(|v| v["id"] == cid))
        }
        .ok_or_else(|| format!("Unresolved command {mid}/{cid}"))?;
        let (kind, payload) =
            encode(cmd).map_err(|e| format!("{}: {e}", cmd["name"].as_str().unwrap_or(cid)))?;
        let n = append_command(p, cmd["name"].as_str().unwrap_or(cid), kind, &payload)?;
        indexes.insert(key, n);
        Ok(n)
    }
    let routes = c["routes"].as_object().ok_or("Missing routes")?;
    for (label, r) in routes {
        aliases.insert(label.clone(), resolve(&mut p, r, ir, &mut indexes)?);
    }
    // Resolve leaves before adding macros so macro-only and sequence-only activities are importable.
    for field in ["sequence", "stop_sequence"] {
        if let Some(steps) = c[field].as_array() {
            for step in steps {
                resolve(&mut p, &step["route"], ir, &mut indexes)?;
            }
        }
    }
    if let Some(macros) = c["control_macros"].as_object() {
        for steps in macros.values() {
            for step in steps.as_array().ok_or("Invalid macro")? {
                resolve(&mut p, &step["route"], ir, &mut indexes)?;
            }
        }
    }
    if p.base.is_empty() {
        return Err("No transferable commands".into());
    }
    if activity {
        p.base = layout::set_activity(&p.base, true, &[], &[])?;
    }
    if let Some(macros) = c["control_macros"].as_object() {
        for (control, steps) in macros {
            let mut data = vec![];
            for step in steps.as_array().ok_or("Invalid macro")? {
                data.push(resolve(&mut p, &step["route"], ir, &mut indexes)?);
                put16(
                    &mut data,
                    step["delay_ms"]
                        .as_u64()
                        .filter(|v| *v <= 30000)
                        .ok_or("Invalid delay")? as u16,
                );
            }
            aliases.insert(control.clone(), append_command(&mut p, control, 3, &data)?);
        }
    }
    if activity {
        let mut phases = [vec![], vec![]];
        for (i, k) in ["sequence", "stop_sequence"].iter().enumerate() {
            if let Some(steps) = c[*k].as_array() {
                for step in steps {
                    let command = resolve(&mut p, &step["route"], ir, &mut indexes)?;
                    let delay_ms = step["delay_ms"]
                        .as_u64()
                        .filter(|v| *v <= 30000)
                        .ok_or("Invalid delay")? as u16;
                    let retain =
                        crate::studio_tools::retain_tag(step["retain"].as_str().unwrap_or(""))?;
                    phases[i].push(ActivityStep {
                        command,
                        delay_ms,
                        retain,
                    });
                }
            }
        }
        p.base = layout::set_activity(&p.base, true, &phases[0], &phases[1])?;
    }
    let i = layout::base_info(&p.base)?;
    for (n, k) in KEYS.iter().enumerate() {
        p.base[40 + n] = *aliases.get(*k).unwrap_or(&255);
    }
    for (n, k) in ["Up", "Left", "OK", "Right", "Down"].iter().enumerate() {
        p.base[i.ext + 24 + n] = *aliases.get(*k).unwrap_or(&255);
    }
    let hash = Sha256::digest([b"PicoRem.Context.v2\0".as_slice(), id.as_bytes()].concat());
    p.base[i.ext + 4..i.ext + 20].copy_from_slice(&hash[..16]);
    if let Some(h) = id
        .strip_prefix("recovered-")
        .filter(|s| s.len() == 32 && s.bytes().all(|c| c.is_ascii_hexdigit()))
    {
        let mut bytes = [0; 16];
        for n in 0..16 {
            bytes[n] = u8::from_str_radix(&h[n * 2..n * 2 + 2], 16).unwrap();
        }
        if bytes != [0; 16] {
            p.base[i.ext + 4..i.ext + 20].copy_from_slice(&bytes);
        }
    }
    let mut p = Project::from_base(&p.base)?;
    let mut hold = BTreeMap::new();
    if let Some(policies) = c["hold"].as_object() {
        for (label, v) in policies {
            if !aliases.contains_key(label) {
                continue;
            }
            let policy = crate::simulation::HoldPolicy::from_legacy(v)?;
            let key = if KEYS.contains(&label.as_str()) {
                label.clone()
            } else {
                format!(
                    "touch:{}",
                    clean_name(label.trim_start_matches("touch:"), 47)
                )
            };
            hold.insert(key, policy);
        }
    }
    // Preserve the explicit legacy tile order and labels. Standard layouts expose
    // command names, but explicit custom layouts must not silently add extra tiles.
    if let Some(tiles) = c["layout"]
        .as_array()
        .filter(|a| !a.is_empty() || c["recovered_custom_empty"] == true)
    {
        let mut items = vec![];
        for tile in tiles {
            let label = clean_name(tile["label"].as_str().unwrap_or("Command"), 47);
            let control = tile["control"].as_str().ok_or("Invalid touch tile")?;
            let &n = aliases.get(control).ok_or("Unresolved legacy touch tile")?;
            if let Some(v) = c["hold"].get(control) {
                hold.insert(
                    format!("touch:{label}"),
                    crate::simulation::HoldPolicy::from_legacy(v)?,
                );
            }
            items.push((label, n));
        }
        p.pages = items
            .chunks(8)
            .enumerate()
            .map(|(pi, chunk)| layout::Page {
                name: format!("Page {}", pi + 1),
                widgets: chunk
                    .iter()
                    .enumerate()
                    .map(|(j, (label, n))| {
                        let mut w = layout::Widget::new(1, (j % 2 * 15) as u8, (j / 2 * 7) as u8);
                        w.w = 15;
                        w.h = 7;
                        w.label = label.clone();
                        w.action = *n as u16;
                        w
                    })
                    .collect(),
            })
            .collect();
        if p.pages.is_empty() {
            p.pages.push(layout::Page {
                name: "Main".into(),
                widgets: vec![],
            });
        }
    } else if let Some(policies) = c["hold"].as_object() {
        for (key, policy) in policies {
            if KEYS.contains(&key.as_str()) {
                continue;
            }
            if let Some(n) = aliases.get(key) {
                let name = &i.names[*n as usize];
                hold.insert(
                    format!("touch:{name}"),
                    crate::simulation::HoldPolicy::from_legacy(policy)?,
                );
            }
        }
    }
    p.validate_layout()?;
    Ok((p, hold))
}
